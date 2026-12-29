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

/// System roots that may never be deleted themselves. Contents of the
/// larger ones (`/usr`, `/var`, `/home`) stay manageable — site docroots
/// under `/var/www` and user files under `/home/<user>` are legitimate.
const PROTECTED_EXACT: &[&str] = &[
    "/", "/etc", "/bin", "/sbin", "/usr", "/var", "/home", "/boot", "/root", "/sys", "/proc",
    "/dev",
];

/// Sensitive trees where *nothing* beneath may be written to, deleted, or
/// chmodded through the file API — this is what stops `/etc/passwd`,
/// `/etc/cron.d/*`, and `/root/.ssh/authorized_keys` from being reachable
/// by a merely-exact-match check.
const PROTECTED_PREFIX: &[&str] = &[
    "/etc", "/boot", "/root", "/bin", "/sbin", "/sys", "/proc", "/dev",
];

fn path_is_or_under(trimmed: &str, root: &str) -> bool {
    trimmed == root || trimmed.starts_with(&format!("{root}/"))
}

/// Normalize a path string for protected-root comparison: forward slashes,
/// no trailing slash, and no Windows drive/UNC prefix (`C:/etc`, `//?/C:/etc`
/// both become `/etc`). Production targets are Linux; this keeps the check
/// (and its tests) correct on Windows dev machines too.
fn normalize_for_protected(s: &str) -> String {
    let mut s = s.replace('\\', "/");
    if let Some(rest) = s.strip_prefix("//?/") {
        s = rest.to_string();
    }
    if s.len() >= 2 && s.as_bytes()[1] == b':' {
        s = s[2..].to_string();
    }
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    }
}

fn is_protected_str(trimmed: &str) -> bool {
    if PROTECTED_EXACT.contains(&trimmed) {
        return true;
    }
    if PROTECTED_PREFIX
        .iter()
        .any(|root| path_is_or_under(trimmed, root))
    {
        return true;
    }
    // The panel's own state directory must never be reachable either
    // (it lives under /etc by default, but CARBON_CONFIG_DIR may move it).
    let cfg_dir = crate::platform::paths::config_dir()
        .to_string_lossy()
        .into_owned();
    let cfg_trimmed = normalize_for_protected(&cfg_dir);
    if path_is_or_under(trimmed, &cfg_trimmed) {
        return true;
    }
    // The operator's home root itself (legacy: /home/arduino) is protected
    // from deletion the same way /home is.
    let home = crate::platform::paths::default_home_string();
    trimmed == normalize_for_protected(&home)
}

pub fn is_protected_canonical(p: &Path) -> bool {
    // Check both the canonicalized form (resolves symlinks/`..`) and the raw
    // lexical form (canonicalize can fail or mangle Unix paths off-Linux).
    let canonical = canonical_or_parent(p);
    is_protected_str(&normalize_for_protected(&canonical.to_string_lossy()))
        || is_protected_str(&normalize_for_protected(&p.to_string_lossy()))
}

/// Refuse archives with absolute/`..` entry names or link entries (zip/tar
/// slip). Pure name check shared by both formats.
pub fn archive_names_safe(names: &[String]) -> bool {
    crate::features::backups::local::validate_tar_listing(names)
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
        // Use the plain listing for entry names: verbose `-tvzf` rows end
        // with the name, and `split_whitespace().last()` would truncate
        // names containing spaces (`../evil dir/file` -> `file`), letting
        // traversal slip past `archive_names_safe`. `-tzf` prints one full
        // name per line, spaces intact.
        let names_out = Command::new("tar")
            .args(["-tzf", src])
            .output()
            .map_err(|e| format!("cannot list archive: {e}"))?;
        if !names_out.status.success() {
            return Err("archive is not a readable tar.gz".to_string());
        }
        let names: Vec<String> = String::from_utf8_lossy(&names_out.stdout)
            .lines()
            .map(|s| s.to_string())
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
    let raw_path = q
        .path
        .unwrap_or_else(crate::platform::paths::default_home_string);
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
    if is_protected_canonical(&dir) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "protected system path" })),
        )
            .into_response();
    }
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
    if is_protected_canonical(&out_path) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "protected system path" })),
        )
            .into_response();
    }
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
    if is_protected_canonical(&dst) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "protected system path" })),
        )
            .into_response();
    }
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
    if is_protected_canonical(&from) || is_protected_canonical(&to) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "protected system path" })),
        )
            .into_response();
    }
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
    let base = q
        .path
        .unwrap_or_else(crate::platform::paths::default_home_string);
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
            // Header safety: a filename containing `"`/CR/LF (legal on
            // Linux) must never reach Content-Disposition verbatim —
            // invalid header values panic in axum's response conversion,
            // and the release profile uses panic=abort.
            let name: String = name
                .chars()
                .map(|c| {
                    if matches!(c, '"' | '\\' | '\r' | '\n') {
                        '_'
                    } else {
                        c
                    }
                })
                .collect();
            let name = if name.is_empty() {
                "download".to_string()
            } else {
                name
            };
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
    let target = PathBuf::from(&raw_path);
    if raw_path.trim_end_matches('/').is_empty() || is_protected_canonical(&target) {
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
    let res = move_to_trash(&target).await;
    match res {
        Ok(item) => {
            crate::features::observability::activity::record(
                "files",
                &format!("trashed {raw_path}"),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "trashed", "path": raw_path, "trash_id": item.id })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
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
                crate::features::observability::activity::record(
                    "files",
                    &format!("chmod {mode} {}", body.path),
                    "ok",
                );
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
    let mut deleted = 0usize;
    let mut errors = Vec::new();
    for raw_path in body.paths {
        let target = PathBuf::from(&raw_path);
        if raw_path.trim_end_matches('/').is_empty() || is_protected_canonical(&target) {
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
    crate::features::observability::activity::record(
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

// ---------- Recycle Bin (`FIL-02`) ----------

#[derive(Clone, Serialize, Deserialize)]
pub struct TrashItem {
    pub id: String,
    pub name: String,
    pub original_path: String,
    pub stored_name: String,
    pub is_dir: bool,
    pub deleted_epoch: u64,
}

fn trash_dir() -> PathBuf {
    crate::platform::paths::data_dir().join(".carbon-trash")
}

fn trash_meta_path() -> PathBuf {
    crate::platform::paths::config_file("trash.json")
}

fn load_trash() -> Vec<TrashItem> {
    crate::store::state_db::load("trash", &trash_meta_path()).unwrap_or_default()
}

fn save_trash(items: &[TrashItem]) -> Result<(), String> {
    crate::store::state_db::save("trash", &trash_meta_path(), &items.to_vec())
}

fn safe_trash_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Recursively copy a directory tree (used by the trash EXDEV fallback).
async fn copy_tree(src: &std::path::Path, dest: &std::path::Path) -> Result<(), String> {
    tokio::fs::create_dir_all(dest)
        .await
        .map_err(|e| e.to_string())?;
    let mut entries = tokio::fs::read_dir(src).await.map_err(|e| e.to_string())?;
    while let Some(entry) = entries.next_entry().await.map_err(|e| e.to_string())? {
        let from = entry.path();
        let to = dest.join(entry.file_name());
        let ft = entry.metadata().await.map_err(|e| e.to_string())?;
        if ft.is_dir() {
            Box::pin(copy_tree(&from, &to)).await?;
        } else if ft.is_file() {
            tokio::fs::copy(&from, &to)
                .await
                .map_err(|e| e.to_string())?;
        }
        // Symlinks and special files are skipped rather than followed.
    }
    Ok(())
}

async fn move_to_trash(target: &std::path::Path) -> Result<TrashItem, String> {
    let tdir = trash_dir();
    tokio::fs::create_dir_all(&tdir)
        .await
        .map_err(|e| e.to_string())?;
    let id = crate::features::identity::auth::random_hex(6);
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("item")
        .to_string();
    let stored_name = format!("{id}__{name}");
    let dest = tdir.join(&stored_name);
    let is_dir = target.is_dir();

    if tokio::fs::rename(target, &dest).await.is_err() {
        // Cross-device fallback (EXDEV): copy first, only then remove the
        // original. Never delete a directory tree that was not copied.
        if is_dir {
            copy_tree(target, &dest).await?;
            tokio::fs::remove_dir_all(target)
                .await
                .map_err(|e| e.to_string())?;
        } else {
            tokio::fs::copy(target, &dest)
                .await
                .map_err(|e| e.to_string())?;
            tokio::fs::remove_file(target)
                .await
                .map_err(|e| e.to_string())?;
        }
    }

    let deleted_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let item = TrashItem {
        id,
        name,
        original_path: target.to_string_lossy().to_string(),
        stored_name,
        is_dir,
        deleted_epoch,
    };
    let mut items = load_trash();
    items.insert(0, item.clone());
    items.truncate(200);
    save_trash(&items)?;
    Ok(item)
}

pub async fn list_trash() -> impl IntoResponse {
    Json(serde_json::json!({ "items": load_trash() }))
}

pub async fn restore_trash(
    axum::extract::Path(id): axum::extract::Path<String>,
) -> impl IntoResponse {
    if !safe_trash_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid trash id" })),
        )
            .into_response();
    }
    let mut items = load_trash();
    let Some(pos) = items.iter().position(|i| i.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "trash item not found" })),
        )
            .into_response();
    };
    let item = items[pos].clone();
    let src = trash_dir().join(&item.stored_name);
    let dest = PathBuf::from(&item.original_path);
    if !src.exists() {
        items.remove(pos);
        let _ = save_trash(&items);
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "stored trash file no longer exists" })),
        )
            .into_response();
    }
    if let Some(parent) = dest.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let res = match tokio::fs::rename(&src, &dest).await {
        Ok(()) => Ok(()),
        Err(_) if !item.is_dir => match tokio::fs::copy(&src, &dest).await {
            Ok(_) => tokio::fs::remove_file(&src)
                .await
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        },
        Err(e) => Err(e.to_string()),
    };
    match res {
        Ok(()) => {
            items.remove(pos);
            let _ = save_trash(&items);
            crate::features::observability::activity::record(
                "files",
                &format!("restored {}", item.original_path),
                "ok",
            );
            Json(serde_json::json!({ "status": "restored", "path": item.original_path }))
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn purge_trash_item(
    axum::extract::Path(id): axum::extract::Path<String>,
) -> impl IntoResponse {
    if !safe_trash_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid trash id" })),
        )
            .into_response();
    }
    let mut items = load_trash();
    let Some(pos) = items.iter().position(|i| i.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "trash item not found" })),
        )
            .into_response();
    };
    let item = items.remove(pos);
    let src = trash_dir().join(&item.stored_name);
    if src.exists() {
        let _ = if item.is_dir {
            tokio::fs::remove_dir_all(&src).await
        } else {
            tokio::fs::remove_file(&src).await
        };
    }
    let _ = save_trash(&items);
    crate::features::observability::activity::record(
        "files",
        &format!("purged trash {}", item.name),
        "ok",
    );
    Json(serde_json::json!({ "status": "purged", "id": id })).into_response()
}

pub async fn empty_trash() -> impl IntoResponse {
    let tdir = trash_dir();
    if tdir.exists() {
        let _ = tokio::fs::remove_dir_all(&tdir).await;
    }
    let _ = save_trash(&[]);
    crate::features::observability::activity::record("files", "emptied recycle bin", "ok");
    Json(serde_json::json!({ "status": "emptied" }))
}

fn dir_size_bounded(path: &Path, max_entries: usize) -> u64 {
    let mut total = 0u64;
    let mut seen = 0usize;
    let mut stack = vec![path.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.flatten() {
            seen += 1;
            if seen > max_entries {
                return total;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_file() {
                total = total.saturating_add(entry.metadata().map(|m| m.len()).unwrap_or(0));
            } else if ft.is_dir() {
                stack.push(entry.path());
            }
        }
    }
    total
}

/// Read-only disk usage breakdown for immediate children of `path` (`FIL-05`).
pub async fn disk_usage(Query(q): Query<PathQuery>) -> impl IntoResponse {
    let raw = q.path.unwrap_or_else(|| "/".to_string());
    let root = PathBuf::from(&raw);
    if !is_safe_path(&root) || !root.is_dir() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid directory path" })),
        )
            .into_response();
    }

    let items = tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let Ok(rd) = fs::read_dir(&root) else {
            return (out, 0u64);
        };
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let size_bytes = if ft.is_file() {
                entry.metadata().map(|m| m.len()).unwrap_or(0)
            } else if ft.is_dir() {
                dir_size_bounded(&path, 5_000)
            } else {
                0
            };
            out.push(serde_json::json!({
                "name": name,
                "path": path.to_string_lossy(),
                "is_dir": ft.is_dir(),
                "size_bytes": size_bytes,
            }));
        }
        out.sort_by(|a, b| {
            b["size_bytes"]
                .as_u64()
                .unwrap_or(0)
                .cmp(&a["size_bytes"].as_u64().unwrap_or(0))
        });
        out.truncate(30);
        let total: u64 = out
            .iter()
            .map(|i| i["size_bytes"].as_u64().unwrap_or(0))
            .sum();
        (out, total)
    })
    .await
    .unwrap_or_else(|_| (Vec::new(), 0));

    (
        StatusCode::OK,
        Json(serde_json::json!({
            "path": raw,
            "total_bytes": items.1,
            "items": items.0,
        })),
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

    #[test]
    fn test_protected_paths_cover_sensitive_trees() {
        // Exact system roots
        for p in ["/", "/etc", "/usr", "/var", "/home", "/boot", "/root"] {
            assert!(is_protected_canonical(Path::new(p)), "{p}");
        }
        // Everything beneath sensitive trees, not just the roots themselves
        for p in [
            "/etc/passwd",
            "/etc/cron.d/evil",
            "/etc/carbon-panel/config.json",
            "/root/.ssh/authorized_keys",
            "/boot/vmlinuz",
        ] {
            assert!(is_protected_canonical(Path::new(p)), "{p}");
        }
        // Legitimate managed content stays reachable
        assert!(!is_protected_canonical(Path::new(
            "/var/www/site/index.html"
        )));
        assert!(!is_protected_canonical(Path::new(
            "/home/someone/project/file.txt"
        )));
    }

    #[test]
    fn test_safe_trash_id() {
        assert!(safe_trash_id("abc123def456"));
        assert!(!safe_trash_id("../evil"));
        assert!(!safe_trash_id(""));
    }
}
