use axum::{
    body::Body,
    extract::Query,
    http::{header, StatusCode},
    response::IntoResponse,
    Json,
};
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::UNIX_EPOCH,
};
use tokio::io::AsyncWriteExt;

const MAX_UPLOAD_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Deserialize)]
pub struct PathQuery {
    pub path: Option<String>,
}

#[derive(Deserialize)]
pub struct UploadQuery {
    pub dir: String,
    pub name: String,
}

#[derive(Deserialize)]
pub struct WriteFileBody {
    pub path: String,
    pub content: String,
}

#[derive(Deserialize)]
pub struct MkdirBody {
    pub path: String,
}

#[derive(Deserialize)]
pub struct RenameBody {
    pub from: String,
    pub to: String,
}

#[derive(Deserialize)]
pub struct SearchQuery {
    pub path: Option<String>,
    pub q: String,
}

#[derive(Deserialize)]
pub struct CompressBody {
    pub paths: Vec<String>,
    pub output: String,
}

#[derive(Deserialize)]
pub struct ExtractBody {
    pub path: String,
    pub dest: String,
}

#[derive(Serialize)]
pub struct FileEntry {
    pub name: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub modified_epoch: u64,
}

#[derive(Serialize)]
pub struct FileListResponse {
    pub path: String,
    pub entries: Vec<FileEntry>,
}

pub fn is_safe_path(p: &Path) -> bool {
    let s = p.to_string_lossy();
    s.starts_with('/')
        && !p
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Resolve symlinks (of the path itself, or its parent for not-yet-existing
/// targets) so protected-path checks can't be bypassed with a symlink.
pub fn canonical_or_parent(p: &Path) -> PathBuf {
    if let Ok(c) = fs::canonicalize(p) {
        return c;
    }
    match (p.parent(), p.file_name()) {
        (Some(parent), Some(name)) => match fs::canonicalize(parent) {
            Ok(c) => c.join(name),
            Err(_) => p.to_path_buf(),
        },
        _ => p.to_path_buf(),
    }
}

const PROTECTED_PATHS: &[&str] = &[
    "/", "/etc", "/bin", "/usr", "/var", "/home", "/boot", "/root",
];

pub fn is_protected_canonical(p: &Path) -> bool {
    let canonical = canonical_or_parent(p);
    let s = canonical.to_string_lossy().into_owned();
    let trimmed = s.trim_end_matches('/');
    let trimmed = if trimmed.is_empty() { "/" } else { trimmed };
    if PROTECTED_PATHS.contains(&trimmed) {
        return true;
    }
    // The operator's home root itself (legacy: /home/arduino) is protected
    // from deletion the same way /home is.
    let home = crate::paths::default_home_string();
    trimmed == home.trim_end_matches('/')
}

/// Refuse archives with absolute/`..` entry names or link entries (zip/tar
/// slip). Pure name check shared by both formats.
pub fn archive_names_safe(names: &[String]) -> bool {
    crate::backups::validate_tar_listing(names)
}

/// True if a `tar -tvzf` verbose listing contains symlink/hardlink entries
/// (typeflags `l`/`h` in the first column) — extracting them could plant a
/// link out of the destination tree. Pure — unit-tested.
pub fn tar_listing_has_links(verbose_listing: &str) -> bool {
    verbose_listing
        .lines()
        .any(|l| matches!(l.chars().next(), Some('l') | Some('h')))
}

/// List archive entries and validate them before extraction. Runs the
/// listing tools without extracting anything.
fn validate_archive_before_extract(src: &str, is_zip: bool) -> Result<(), String> {
    if is_zip {
        let out = Command::new("zipinfo")
            .args(["-1", src])
            .output()
            .or_else(|_| {
                Command::new("unzip").args(["-l", src]).output().map(|o| {
                    // `unzip -l` column 4+ is the filename; header/footer filtered by age of format.
                    let text = String::from_utf8_lossy(&o.stdout).to_string();
                    let names: Vec<String> = text
                        .lines()
                        .skip(3)
                        .filter(|l| !l.starts_with("---") && !l.contains("files"))
                        .filter_map(|l| {
                            let mut parts = l.splitn(4, char::is_whitespace);
                            parts
                                .nth(3)
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty())
                        })
                        .collect();
                    std::process::Output {
                        status: o.status,
                        stdout: names.join("\n").into_bytes(),
                        stderr: o.stderr,
                    }
                })
            });
        let out = out.map_err(|e| format!("cannot list zip archive: {e}"))?;
        if !out.status.success() {
            return Err("archive is not a readable zip".to_string());
        }
        let names: Vec<String> = String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|s| s.to_string())
            .collect();
        if !archive_names_safe(&names) {
            return Err("archive contains unsafe paths; refusing to extract".to_string());
        }
        Ok(())
    } else {
        let out = Command::new("tar")
            .args(["-tvzf", src])
            .output()
            .map_err(|e| format!("cannot list archive: {e}"))?;
        if !out.status.success() {
            return Err("archive is not a readable tar.gz".to_string());
        }
        let text = String::from_utf8_lossy(&out.stdout).to_string();
        if tar_listing_has_links(&text) {
            return Err(
                "archive contains symlink/hardlink entries; refusing to extract".to_string(),
            );
        }
        let names: Vec<String> = text
            .lines()
            .filter_map(|l| l.split_whitespace().last().map(|s| s.to_string()))
            .collect();
        if !archive_names_safe(&names) {
            return Err("archive contains unsafe paths; refusing to extract".to_string());
        }
        Ok(())
    }
}

/// Stream a file as the response body in 64 KiB chunks — never reads the
/// whole file into memory.
pub(crate) async fn stream_file_body(target: &Path) -> Result<Body, (StatusCode, &'static str)> {
    use tokio::io::AsyncReadExt;
    let file = tokio::fs::File::open(target)
        .await
        .map_err(|_| (StatusCode::INTERNAL_SERVER_ERROR, "failed to open file"))?;
    let stream = futures_util::stream::try_unfold(file, |mut f| async move {
        let mut buf = vec![0u8; 64 * 1024];
        match f.read(&mut buf).await {
            Ok(0) => Ok(None),
            Ok(n) => {
                buf.truncate(n);
                Ok(Some((bytes::Bytes::from(buf), f)))
            }
            Err(e) => Err(e),
        }
    });
    Ok(Body::from_stream(stream))
}

pub async fn list_files(Query(q): Query<PathQuery>) -> impl IntoResponse {
    let raw_path = q.path.unwrap_or_else(crate::paths::default_home_string);
    let target = PathBuf::from(&raw_path);
    if !is_safe_path(&target) || !target.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid or missing directory", "path": raw_path })),
        )
            .into_response();
    }

    let mut entries = Vec::new();
    if let Ok(rd) = fs::read_dir(&target) {
        for item in rd.flatten() {
            let meta = match item.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            let modified_epoch = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            entries.push(FileEntry {
                name: item.file_name().to_string_lossy().to_string(),
                is_dir: meta.is_dir(),
                size_bytes: meta.len(),
                modified_epoch,
            });
        }
    }

    entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
    (
        StatusCode::OK,
        Json(FileListResponse {
            path: raw_path,
            entries,
        }),
    )
        .into_response()
}

pub async fn read_file(Query(q): Query<PathQuery>) -> impl IntoResponse {
    let Some(raw_path) = q.path else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "missing path" })),
        )
            .into_response();
    };
    let target = PathBuf::from(&raw_path);
    if !is_safe_path(&target) || !target.is_file() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid or missing file" })),
        )
            .into_response();
    }
    let meta = match tokio::fs::metadata(&target).await {
        Ok(m) => m,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };
    if meta.len() > 2 * 1024 * 1024 {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(serde_json::json!({ "error": "file exceeds 2 MiB text read limit" })),
        )
            .into_response();
    }
    match tokio::fs::read_to_string(&target).await {
        Ok(content) => (StatusCode::OK, Json(serde_json::json!({ "path": raw_path, "size_bytes": meta.len(), "content": content }))).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(serde_json::json!({ "error": format!("not valid utf-8: {e}") }))).into_response(),
    }
}

pub async fn write_file(Json(body): Json<WriteFileBody>) -> impl IntoResponse {
    let target = PathBuf::from(&body.path);
    if is_protected_canonical(&target) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "protected system path" })),
        )
            .into_response();
    }
    if !is_safe_path(&target) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid path" })),
        )
            .into_response();
    }
    if let Some(parent) = target.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    match tokio::fs::write(&target, body.content.as_bytes()).await {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!({ "status": "ok", "path": body.path, "bytes": body.content.len() }))).into_response(),
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": e.to_string() }))).into_response(),
    }
}

pub async fn upload_file(Query(q): Query<UploadQuery>, body: Body) -> impl IntoResponse {
    let clean_name = Path::new(&q.name)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if clean_name.is_empty() || clean_name == "." || clean_name == ".." {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid filename" })),
        )
            .into_response();
    }
    let dir = PathBuf::from(&q.dir);
    if !is_safe_path(&dir) || !dir.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid target directory" })),
        )
            .into_response();
    }
    let dest = dir.join(&clean_name);
    let mut file = match tokio::fs::File::create(&dest).await {
        Ok(f) => f,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };
    let mut stream = body.into_data_stream();
    let mut written: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(serde_json::json!({ "error": e.to_string() })),
                )
                    .into_response()
            }
        };
        written += bytes.len() as u64;
        if written > MAX_UPLOAD_BYTES {
            let _ = tokio::fs::remove_file(&dest).await;
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(serde_json::json!({ "error": "upload exceeds 256 MiB limit" })),
            )
                .into_response();
        }
        if let Err(e) = file.write_all(&bytes).await {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response();
        }
    }
    let _ = file.flush().await;
    (
        StatusCode::OK,
        Json(serde_json::json!({ "status": "uploaded", "path": dest.to_string_lossy(), "bytes": written })),
    )
        .into_response()
}

pub async fn compress_files(Json(body): Json<CompressBody>) -> impl IntoResponse {
    let out_path = PathBuf::from(&body.output);
    if body.paths.is_empty() || !is_safe_path(&out_path) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid paths or output" })),
        )
            .into_response();
    }
    for p in &body.paths {
        if !is_safe_path(Path::new(p)) || !Path::new(p).exists() {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": format!("invalid source path: {p}") })),
            )
                .into_response();
        }
    }
    let out_lower = body.output.to_ascii_lowercase();
    let res = tokio::task::spawn_blocking(move || {
        if out_lower.ends_with(".zip") {
            let mut cmd = Command::new("zip");
            cmd.arg("-r").arg(&body.output);
            for p in &body.paths {
                cmd.arg(p);
            }
            cmd.output()
        } else {
            let mut cmd = Command::new("tar");
            cmd.arg("-czf").arg(&body.output);
            for p in &body.paths {
                let path = Path::new(p);
                if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
                    cmd.arg("-C").arg(parent).arg(name);
                } else {
                    cmd.arg(p);
                }
            }
            cmd.output()
        }
    })
    .await;

    match res {
        Ok(Ok(o)) if o.status.success() => (StatusCode::OK, Json(serde_json::json!({ "status": "compressed", "output": out_path.to_string_lossy() }))).into_response(),
        Ok(Ok(o)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim().to_string() }))).into_response(),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "archive command failed" }))).into_response(),
    }
}

pub async fn extract_archive(Json(body): Json<ExtractBody>) -> impl IntoResponse {
    let src = PathBuf::from(&body.path);
    let dst = PathBuf::from(&body.dest);
    if !is_safe_path(&src) || !src.is_file() || !is_safe_path(&dst) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid archive or destination" })),
        )
            .into_response();
    }
    let _ = fs::create_dir_all(&dst);
    let lower = body.path.to_ascii_lowercase();
    let is_zip = lower.ends_with(".zip");
    let src_for_validation = body.path.clone();
    let validation = tokio::task::spawn_blocking(move || {
        validate_archive_before_extract(&src_for_validation, is_zip)
    })
    .await;
    match validation {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": e })),
            )
                .into_response()
        }
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": "archive validation failed" })),
            )
                .into_response()
        }
    }
    let res = tokio::task::spawn_blocking(move || {
        if lower.ends_with(".zip") {
            Command::new("unzip")
                .args(["-o", &body.path, "-d", &body.dest])
                .output()
        } else {
            Command::new("tar")
                .args(["-xzf", &body.path, "-C", &body.dest])
                .output()
        }
    })
    .await;

    match res {
        Ok(Ok(o)) if o.status.success() => (StatusCode::OK, Json(serde_json::json!({ "status": "extracted", "dest": dst.to_string_lossy() }))).into_response(),
        Ok(Ok(o)) => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim().to_string() }))).into_response(),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, Json(serde_json::json!({ "error": "extract command failed" }))).into_response(),
    }
}

pub async fn mkdir(Json(body): Json<MkdirBody>) -> impl IntoResponse {
    let target = PathBuf::from(&body.path);
    if !is_safe_path(&target) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid path" })),
        )
            .into_response();
    }
    match tokio::fs::create_dir_all(&target).await {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "ok", "path": body.path })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub async fn rename_path(Json(body): Json<RenameBody>) -> impl IntoResponse {
    let from = PathBuf::from(&body.from);
    let to = PathBuf::from(&body.to);
    if !is_safe_path(&from) || !is_safe_path(&to) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid path" })),
        )
            .into_response();
    }
    match tokio::fs::rename(&from, &to).await {
        Ok(_) => (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "ok", "from": body.from, "to": body.to })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub async fn search_files(Query(q): Query<SearchQuery>) -> impl IntoResponse {
    let base = q.path.unwrap_or_else(crate::paths::default_home_string);
    let needle = q.q.to_ascii_lowercase();
    let root = PathBuf::from(&base);
    if !is_safe_path(&root) || !root.is_dir() || needle.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid search parameters" })),
        )
            .into_response();
    }
    let mut matches = Vec::new();
    let mut stack = vec![(root, 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if depth > 4 || matches.len() >= 100 {
            break;
        }
        if let Ok(rd) = fs::read_dir(&dir) {
            for entry in rd.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let path = entry.path();
                if name.to_ascii_lowercase().contains(&needle) {
                    matches.push(path.to_string_lossy().to_string());
                    if matches.len() >= 100 {
                        break;
                    }
                }
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) && !name.starts_with('.')
                {
                    stack.push((path, depth + 1));
                }
            }
        }
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({ "base": base, "query": q.q, "matches": matches })),
    )
        .into_response()
}

pub async fn download_file(Query(q): Query<PathQuery>) -> impl IntoResponse {
    let Some(raw) = q.path else {
        return (StatusCode::BAD_REQUEST, "missing path").into_response();
    };
    let target = PathBuf::from(&raw);
    if !is_safe_path(&target) || !target.is_file() {
        return (StatusCode::NOT_FOUND, "file not found").into_response();
    }
    match stream_file_body(&target).await {
        Ok(body) => {
            let name = target
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "download".to_string());
            let mime = mime_guess::from_path(&target).first_or_octet_stream();
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, mime.as_ref().to_string()),
                    (
                        header::CONTENT_DISPOSITION,
                        format!("attachment; filename=\"{name}\""),
                    ),
                ],
                body,
            )
                .into_response()
        }
        Err((code, msg)) => (code, msg).into_response(),
    }
}

pub async fn delete_path(Query(q): Query<PathQuery>) -> impl IntoResponse {
    let Some(raw_path) = q.path else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "missing path" })),
        )
            .into_response();
    };
    const BLOCKED: &[&str] = &[
        "/",
        "/etc",
        "/bin",
        "/usr",
        "/var",
        "/home",
        "/home/arduino",
        "/boot",
        "/root",
    ];
    let trimmed = raw_path.trim_end_matches('/');
    if trimmed.is_empty() || BLOCKED.contains(&trimmed) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "protected system path" })),
        )
            .into_response();
    }
    let target = PathBuf::from(&raw_path);
    if is_protected_canonical(&target) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "protected system path" })),
        )
            .into_response();
    }
    if !is_safe_path(&target) || !target.exists() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid or missing path" })),
        )
            .into_response();
    }
    let res = if target.is_dir() {
        tokio::fs::remove_dir_all(&target).await
    } else {
        tokio::fs::remove_file(&target).await
    };
    match res {
        Ok(_) => {
            crate::activity::record("files", &format!("deleted {raw_path}"), "ok");
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "deleted", "path": raw_path })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct BulkDeleteBody {
    pub paths: Vec<String>,
}

#[derive(Deserialize)]
pub struct ChmodBody {
    pub path: String,
    pub mode: String,
}

pub async fn chmod_path(Json(body): Json<ChmodBody>) -> impl IntoResponse {
    let target = PathBuf::from(&body.path);
    if is_protected_canonical(&target) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "protected system path" })),
        )
            .into_response();
    }
    if !is_safe_path(&target) || !target.exists() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid or missing path" })),
        )
            .into_response();
    }
    let mode = body.mode.trim();
    if mode.len() < 3 || mode.len() > 4 || !mode.chars().all(|c| ('0'..='7').contains(&c)) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "mode must be octal e.g. 0644 or 755" })),
        )
            .into_response();
    }
    let Ok(parsed) = u32::from_str_radix(mode, 8) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid octal mode" })),
        )
            .into_response();
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match fs::set_permissions(&target, fs::Permissions::from_mode(parsed)) {
            Ok(_) => {
                crate::activity::record("files", &format!("chmod {mode} {}", body.path), "ok");
                (
                    StatusCode::OK,
                    Json(serde_json::json!({ "status": "ok", "mode": mode })),
                )
                    .into_response()
            }
            Err(e) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(serde_json::json!({ "error": e.to_string() })),
            )
                .into_response(),
        }
    }
    #[cfg(not(unix))]
    {
        let _ = parsed;
        (
            StatusCode::OK,
            Json(serde_json::json!({ "status": "ok", "mode": mode })),
        )
            .into_response()
    }
}

pub async fn bulk_delete(Json(body): Json<BulkDeleteBody>) -> impl IntoResponse {
    const BLOCKED: &[&str] = &[
        "/",
        "/etc",
        "/bin",
        "/usr",
        "/var",
        "/home",
        "/home/arduino",
        "/boot",
        "/root",
    ];
    let mut deleted = 0usize;
    let mut errors = Vec::new();
    for raw_path in body.paths {
        let trimmed = raw_path.trim_end_matches('/');
        if trimmed.is_empty() || BLOCKED.contains(&trimmed) {
            errors.push(format!("protected: {raw_path}"));
            continue;
        }
        let target = PathBuf::from(&raw_path);
        if is_protected_canonical(&target) {
            errors.push(format!("protected: {raw_path}"));
            continue;
        }
        if !is_safe_path(&target) || !target.exists() {
            errors.push(format!("missing: {raw_path}"));
            continue;
        }
        let res = if target.is_dir() {
            tokio::fs::remove_dir_all(&target).await
        } else {
            tokio::fs::remove_file(&target).await
        };
        match res {
            Ok(_) => deleted += 1,
            Err(e) => errors.push(format!("{raw_path}: {e}")),
        }
    }
    crate::activity::record(
        "files",
        &format!("bulk deleted {deleted} item(s)"),
        if errors.is_empty() { "ok" } else { "error" },
    );
    (
        StatusCode::OK,
        Json(serde_json::json!({ "deleted": deleted, "errors": errors })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_archive_validation_pure() {
        assert!(archive_names_safe(&[
            "a/b.txt".to_string(),
            "c.txt".to_string()
        ]));
        assert!(!archive_names_safe(&["../evil".to_string()]));
        assert!(!archive_names_safe(&["/etc/passwd".to_string()]));
        assert!(tar_listing_has_links(
            "lrwxrwxrwx user user 0 2024-01-01 00:00 link -> /etc/passwd"
        ));
        assert!(tar_listing_has_links(
            "hrw-r--r-- user user 0 2024-01-01 00:00 hard"
        ));
        assert!(!tar_listing_has_links(
            "-rw-r--r-- user user 12 2024-01-01 00:00 file.txt"
        ));
    }

    #[test]
    fn test_is_safe_path_blocks_traversal() {
        assert!(is_safe_path(Path::new("/home/arduino/test.txt")));
        assert!(!is_safe_path(Path::new("/home/arduino/../etc/shadow")));
        assert!(!is_safe_path(Path::new("relative/path")));
    }
}
