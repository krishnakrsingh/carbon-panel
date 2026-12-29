use axum::{
    body::Body,
    extract::Path as AxumPath,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::process::Stdio;

#[derive(Serialize)]
pub struct DatabaseInstance {
    pub id: String,
    pub name: String,
    pub engine: &'static str,
    pub image: String,
    pub state: String,
    pub port: String,
    pub conn_template: String,
    pub exposed_publicly: bool,
    pub supports_sql: bool,
    pub supports_users: bool,
    pub supports_stats: bool,
}

fn detect_engine(image: &str) -> Option<(&'static str, &'static str)> {
    let low = image.to_ascii_lowercase();
    if low.contains("timescaledb") || low.contains("pgvector") || low.contains("postgres") {
        Some((
            "PostgreSQL",
            "postgresql://postgres:<password>@127.0.0.1:{port}/postgres",
        ))
    } else if low.contains("mariadb") {
        Some(("MariaDB", "mysql://root:<password>@127.0.0.1:{port}/db"))
    } else if low.contains("mysql") {
        Some(("MySQL", "mysql://root:<password>@127.0.0.1:{port}/db"))
    } else if low.contains("valkey") || low.contains("redis") {
        Some(("Redis", "redis://127.0.0.1:{port}"))
    } else if low.contains("mongo") && !low.contains("mongo-express") {
        Some(("MongoDB", "mongodb://root:<password>@127.0.0.1:{port}"))
    } else if low.contains("couchdb") {
        Some(("CouchDB", "http://admin:<password>@127.0.0.1:{port}/_utils"))
    } else if low.contains("meilisearch") {
        Some(("Meilisearch", "http://127.0.0.1:{port}"))
    } else if low.contains("clickhouse") {
        Some(("ClickHouse", "http://default:<password>@127.0.0.1:{port}"))
    } else if low.contains("qdrant") {
        Some(("Qdrant", "http://127.0.0.1:{port}/dashboard"))
    } else if low.contains("influxdb") {
        Some(("InfluxDB", "http://127.0.0.1:{port}"))
    } else if low.contains("neo4j") {
        Some(("Neo4j", "bolt://neo4j:<password>@127.0.0.1:{port}"))
    } else if low.contains("sqlite-web") {
        Some(("SQLite Web", "http://127.0.0.1:{port}"))
    } else {
        None
    }
}

pub async fn list_databases() -> Json<Vec<DatabaseInstance>> {
    let Ok((code, raw)) =
        crate::features::containers::docker_http_raw("GET", "/containers/json?all=1").await
    else {
        return Json(Vec::new());
    };
    if code >= 400 {
        return Json(Vec::new());
    }
    let containers: Vec<serde_json::Value> = serde_json::from_str(&raw).unwrap_or_default();
    let mut dbs = Vec::new();
    for ct in containers {
        let image = ct
            .get("Image")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let Some((engine, tmpl)) = detect_engine(&image) else {
            continue;
        };
        let id: String = ct
            .get("Id")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .chars()
            .take(12)
            .collect();
        let name = ct
            .pointer("/Names/0")
            .and_then(|x| x.as_str())
            .unwrap_or(&id)
            .trim_start_matches('/')
            .to_string();
        let state = ct
            .get("State")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
        let (port, exposed_publicly) = ct
            .get("Ports")
            .and_then(|x| x.as_array())
            .and_then(|arr| {
                arr.iter().find_map(|p| {
                    let pub_p = p.get("PublicPort").and_then(|n| n.as_u64())?;
                    let ip = p.get("IP").and_then(|s| s.as_str()).unwrap_or("");
                    let public = ip == "0.0.0.0" || ip == "::";
                    Some((pub_p.to_string(), public))
                })
            })
            .unwrap_or_else(|| (String::new(), false));
        let conn_template = if port.is_empty() {
            "Not published to host".to_string()
        } else {
            tmpl.replace("{port}", &port)
        };
        let supports_sql = sql_engine(engine);
        let supports_users = matches!(
            engine,
            "PostgreSQL" | "MariaDB" | "MySQL" | "Redis" | "MongoDB"
        );
        let supports_stats = matches!(engine, "PostgreSQL" | "MariaDB" | "MySQL" | "Redis");
        dbs.push(DatabaseInstance {
            id,
            name,
            engine,
            image,
            state,
            port,
            conn_template,
            exposed_publicly,
            supports_sql,
            supports_users,
            supports_stats,
        });
    }
    Json(dbs)
}

// ---------- SQL database management (DB-02/04 core) ----------
//
// Management runs *inside* the database container with its own CLI tools
// (psql/pg_dump, mysql/mysqldump), so credentials already present in the
// container env are used in-place and never travel to (or through) the
// panel. Identifiers are strictly validated before being interpolated.

#[derive(Deserialize)]
pub struct DatabaseNameBody {
    pub name: String,
}

fn sql_engine(engine: &str) -> bool {
    matches!(engine, "PostgreSQL" | "MariaDB" | "MySQL")
}

/// Strict identifier: letter/underscore first, then alphanumerics/`_`/`$`,
/// ≤63 chars. Pure — the injection barrier for every statement below.
pub fn valid_db_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && n.len() <= 63
        && n.chars()
            .next()
            .map(|c| c.is_ascii_alphabetic() || c == '_')
            .unwrap_or(false)
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
}

fn is_reserved_db(engine: &str, name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    match engine {
        "PostgreSQL" => matches!(n.as_str(), "postgres" | "template0" | "template1"),
        "MariaDB" | "MySQL" => matches!(
            n.as_str(),
            "information_schema" | "mysql" | "performance_schema" | "sys"
        ),
        _ => true,
    }
}

pub(crate) struct ContainerInfo {
    pub(crate) engine: String,
    pub(crate) env: std::collections::HashMap<String, String>,
}

pub(crate) async fn container_info(id: &str) -> Result<ContainerInfo, (StatusCode, String)> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err((StatusCode::BAD_REQUEST, "invalid container id".to_string()));
    }
    let (code, body) =
        crate::features::containers::docker_http_raw("GET", &format!("/containers/{id}/json"))
            .await
            .map_err(|e| (StatusCode::SERVICE_UNAVAILABLE, e))?;
    if code >= 400 {
        return Err((StatusCode::NOT_FOUND, "container not found".to_string()));
    }
    let v: serde_json::Value = serde_json::from_str(&body).unwrap_or_default();
    let image = v
        .pointer("/Config/Image")
        .and_then(|x| x.as_str())
        .unwrap_or("");
    let Some((engine, _)) = detect_engine(image) else {
        return Err((
            StatusCode::BAD_REQUEST,
            "not a managed SQL database container".to_string(),
        ));
    };
    let mut env = std::collections::HashMap::new();
    if let Some(arr) = v.pointer("/Config/Env").and_then(|x| x.as_array()) {
        for item in arr {
            if let Some(s) = item.as_str() {
                if let Some((k, val)) = s.split_once('=') {
                    env.insert(k.to_string(), val.to_string());
                }
            }
        }
    }
    Ok(ContainerInfo {
        engine: engine.to_string(),
        env,
    })
}

pub(crate) async fn exec_in_container(
    id: &str,
    args: &[&str],
    stdin_data: Option<&[u8]>,
    timeout_secs: u64,
) -> Result<(bool, Vec<u8>, String), String> {
    let mut full: Vec<String> = vec!["exec".to_string(), "-i".to_string(), id.to_string()];
    full.extend(args.iter().map(|s| s.to_string()));
    let mut cmd = tokio::process::Command::new("docker");
    cmd.args(&full)
        .stdin(if stdin_data.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("docker exec failed to start: {e}"))?;
    // Write stdin from a side task: writing before reading stdout can
    // deadlock once both pipe buffers fill (large restores).
    if let Some(data) = stdin_data {
        if let Some(mut stdin) = child.stdin.take() {
            let data = data.to_vec();
            tokio::spawn(async move {
                use tokio::io::AsyncWriteExt;
                let _ = stdin.write_all(&data).await;
            });
        }
    }
    // Stream stdout with a hard cap enforced *while reading* — the previous
    // wait_with_output buffered unbounded output in RAM and only checked
    // the cap afterwards, so a huge dump could OOM the panel first.
    const CAP: usize = 32 * 1024 * 1024;
    const STDERR_CAP: usize = 1024 * 1024;
    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stderr_task = tokio::spawn(async move {
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];
        loop {
            use tokio::io::AsyncReadExt;
            match stderr_pipe.as_mut().map(|p| p.read(&mut chunk)) {
                Some(fut) => match fut.await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if buf.len() < STDERR_CAP {
                            let take = n.min(STDERR_CAP - buf.len());
                            buf.extend_from_slice(&chunk[..take]);
                        }
                    }
                },
                None => break,
            }
        }
        String::from_utf8_lossy(&buf).into_owned()
    });
    let collect = async move {
        use tokio::io::AsyncReadExt;
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 64 * 1024];
        if let Some(pipe) = stdout_pipe.as_mut() {
            loop {
                match pipe.read(&mut chunk).await {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&chunk[..n]);
                        if buf.len() > CAP {
                            return Err("command output exceeds 32 MiB cap".to_string());
                        }
                    }
                    Err(e) => return Err(format!("docker exec read failed: {e}")),
                }
            }
        }
        let status = child
            .wait()
            .await
            .map_err(|e| format!("docker exec failed: {e}"))?;
        Ok::<(bool, Vec<u8>), String>((status.success(), buf))
    };
    let (success, stdout) =
        match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), collect).await {
            Ok(Ok(pair)) => pair,
            Ok(Err(e)) => return Err(e),
            Err(_) => return Err(format!("docker exec timed out after {timeout_secs}s")),
        };
    let stderr = stderr_task.await.unwrap_or_default();
    Ok((success, stdout, stderr))
}

pub(crate) fn pg_user(info: &ContainerInfo) -> String {
    info.env
        .get("POSTGRES_USER")
        .cloned()
        .unwrap_or_else(|| "postgres".to_string())
}

/// Shell snippet resolving the root password from whichever env var the
/// image sets (MariaDB vs MySQL). The secret value itself never appears in
/// argv — only inside the container's shell.
pub(crate) const MYSQL_PW_SNIPPET: &str = r#"$(command -v mysql || command -v mariadb) -uroot -p"${MARIADB_ROOT_PASSWORD:-$MYSQL_ROOT_PASSWORD}""#;
const MYSQLDUMP_PW_SNIPPET: &str = r#"$(command -v mysqldump || command -v mariadb-dump) -uroot -p"${MARIADB_ROOT_PASSWORD:-$MYSQL_ROOT_PASSWORD}""#;

fn names_sql(engine: &str, user: &str) -> (Vec<String>, Option<String>) {
    match engine {
        "PostgreSQL" => (
            vec![
                "psql".into(),
                "-U".into(),
                user.into(),
                "-d".into(),
                "postgres".into(),
                "-tAc".into(),
                "SELECT datname FROM pg_database WHERE NOT datistemplate ORDER BY 1;".into(),
            ],
            None,
        ),
        _ => (
            vec![
                "sh".into(),
                "-c".into(),
                format!("{MYSQL_PW_SNIPPET} -N -e \"SHOW DATABASES;\""),
            ],
            None,
        ),
    }
}

pub async fn list_database_names(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((code, e)) => return (code, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    if !sql_engine(&info.engine) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "engine does not support SQL database listing" })),
        )
            .into_response();
    }
    let (args, _) = names_sql(&info.engine, &pg_user(&info));
    let args_ref: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    match exec_in_container(&id, &args_ref, None, 30).await {
        Ok((true, stdout, _)) => {
            let names: Vec<String> = String::from_utf8_lossy(&stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            Json(serde_json::json!({ "engine": info.engine, "databases": names })).into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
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

pub async fn create_database(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<DatabaseNameBody>,
) -> impl IntoResponse {
    let name = body.name.trim().to_string();
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((code, e)) => return (code, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    if !sql_engine(&info.engine) || !valid_db_name(&name) || is_reserved_db(&info.engine, &name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid or reserved database name" })),
        )
            .into_response();
    }
    let user = pg_user(&info);
    let owned: Vec<String>;
    let args: Vec<&str> = if info.engine == "PostgreSQL" {
        owned = vec![
            "psql".into(),
            "-U".into(),
            user.clone(),
            "-d".into(),
            "postgres".into(),
            "-v".into(),
            "ON_ERROR_STOP=1".into(),
            "-c".into(),
            format!("CREATE DATABASE \"{name}\";"),
        ];
        owned.iter().map(|s| s.as_str()).collect()
    } else {
        owned = vec![
            "sh".into(),
            "-c".into(),
            format!("{MYSQL_PW_SNIPPET} -e \"CREATE DATABASE IF NOT EXISTS \\`{name}\\`;\""),
        ];
        owned.iter().map(|s| s.as_str()).collect()
    };
    match exec_in_container(&id, &args, None, 60).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "database",
                &format!("created database {name} on {}", info.engine),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "created", "database": name })),
            )
                .into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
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

pub async fn drop_database(AxumPath((id, name)): AxumPath<(String, String)>) -> impl IntoResponse {
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((code, e)) => return (code, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    if !sql_engine(&info.engine) || !valid_db_name(&name) || is_reserved_db(&info.engine, &name) {
        return (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": "invalid or reserved database name; refusing to drop" }))).into_response();
    }
    let user = pg_user(&info);
    let owned: Vec<String>;
    let args: Vec<&str> = if info.engine == "PostgreSQL" {
        owned = vec![
            "psql".into(),
            "-U".into(),
            user.clone(),
            "-d".into(),
            "postgres".into(),
            "-v".into(),
            "ON_ERROR_STOP=1".into(),
            "-c".into(),
            format!("DROP DATABASE IF EXISTS \"{name}\" WITH (FORCE);"),
        ];
        owned.iter().map(|s| s.as_str()).collect()
    } else {
        owned = vec![
            "sh".into(),
            "-c".into(),
            format!("{MYSQL_PW_SNIPPET} -e \"DROP DATABASE IF EXISTS \\`{name}\\`;\""),
        ];
        owned.iter().map(|s| s.as_str()).collect()
    };
    match exec_in_container(&id, &args, None, 60).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "database",
                &format!("dropped database {name} on {}", info.engine),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "dropped", "database": name })),
            )
                .into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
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
        Err((code, e)) => return (code, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    if !sql_engine(&info.engine) || !valid_db_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid database name" })),
        )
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
        Ok((true, stdout, _)) if stdout.is_empty() => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "database dump produced no output" })),
        )
            .into_response(),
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
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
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
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "valid ?database= name required" })),
        )
            .into_response();
    };
    let info = match container_info(&id).await {
        Ok(i) => i,
        Err((code, e)) => return (code, Json(serde_json::json!({ "error": e }))).into_response(),
    };
    if !sql_engine(&info.engine) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "engine does not support SQL restore" })),
        )
            .into_response();
    }
    let sql = match collect_capped(body, 32 * 1024 * 1024).await {
        Ok(s) => s,
        Err(e) => {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
    };
    let is_gzip = sql.len() >= 2 && sql[0] == 0x1f && sql[1] == 0x8b;
    // BKP-02: snapshot the database as it exists *before* the restore
    // overwrites it, so a bad dump is itself recoverable. Best-effort — a
    // failed pre-restore dump is logged loudly but does not block the
    // operator's explicitly requested restore.
    let pre_snapshot = crate::features::backups::local::pre_action_db_backup(&id, &name).await;
    let user = pg_user(&info);
    let owned: Vec<String>;
    let args: Vec<&str> = if info.engine == "PostgreSQL" {
        if is_gzip {
            owned = vec![
                "sh".into(),
                "-c".into(),
                "gzip -dc | psql -U \"$1\" -d \"$2\" -v ON_ERROR_STOP=1".into(),
                "sh".into(),
                user.clone(),
                name.clone(),
            ];
        } else {
            owned = vec![
                "psql".into(),
                "-U".into(),
                user.clone(),
                "-d".into(),
                name.clone(),
                "-v".into(),
                "ON_ERROR_STOP=1".into(),
            ];
        }
        owned.iter().map(|s| s.as_str()).collect()
    } else {
        let prefix = if is_gzip { "gzip -dc | " } else { "" };
        owned = vec![
            "sh".into(),
            "-c".into(),
            format!("{prefix}{MYSQL_PW_SNIPPET} \"$1\""),
            "sh".into(),
            name.clone(),
        ];
        owned.iter().map(|s| s.as_str()).collect()
    };
    match exec_in_container(&id, &args, Some(&sql), 300).await {
        Ok((true, _, _)) => {
            crate::features::observability::activity::record(
                "database",
                &format!("restored dump into {name} ({} bytes)", sql.len()),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({
                    "status": "restored",
                    "database": name,
                    "pre_restore_snapshot": pre_snapshot,
                })),
            )
                .into_response()
        }
        Ok((false, _, stderr)) => (
            StatusCode::INTERNAL_SERVER_ERROR,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_name_validation() {
        assert!(valid_db_name("app_db"));
        assert!(valid_db_name("_private1"));
        assert!(!valid_db_name(""));
        assert!(!valid_db_name("1starts_digit"));
        assert!(!valid_db_name("db; DROP TABLE x"));
        assert!(!valid_db_name("db-name"));
        assert!(!valid_db_name(&"a".repeat(64)));
        assert!(is_reserved_db("PostgreSQL", "postgres"));
        assert!(is_reserved_db("MariaDB", "mysql"));
        assert!(!is_reserved_db("PostgreSQL", "app_db"));
    }
}
