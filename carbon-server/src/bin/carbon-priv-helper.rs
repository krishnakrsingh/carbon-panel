//! carbon-priv-helper — narrow privileged operations for Carbon Panel.
//!
//! In the hardened deployment the `carbon` service runs as an unprivileged
//! user with `NoNewPrivileges=true` and `RestrictSUIDSGID=true`. Because those
//! systemd flags block setuid `sudo`, the preferred transport is daemon mode:
//!
//! ```text
//! carbon-priv-helper --daemon --socket /run/carbon/priv.sock --allowed-uid <uid>
//! ```
//!
//! Every accepted Unix-socket connection is checked via `SO_PEERCRED` so only
//! the configured `carbon` service UID (or root) may issue requests.
//!
//! The CLI mode (`nginx-install-conf`, `nginx-remove-conf`, `nginx-reload`,
//! `waf-install-conf`, `cron-install-job`, `cron-remove-job`) remains available
//! for smoke testing and manual administration.
//!
//! Every argument is validated; file names are Carbon-generated slugs only;
//! content is size-capped; `nginx -t` gates every reload and a failed install
//! rolls the file back.

#[cfg(unix)]
use std::io::{BufRead, BufReader};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const NGINX_CONF_DIR: &str = "/etc/nginx/conf.d";
const NGINX_WAF_DIR: &str = "/etc/nginx/carbon-waf";
const CRON_D_DIR: &str = "/etc/cron.d";
const MAX_CONF_BYTES: usize = 2 * 1024 * 1024;
#[cfg(unix)]
const MAX_REQUEST_BYTES: usize = MAX_CONF_BYTES + 64 * 1024;

#[cfg(unix)]
#[derive(serde::Deserialize)]
struct SocketRequest {
    action: String,
    #[serde(default)]
    file_name: Option<String>,
    #[serde(default)]
    content: Option<String>,
}

#[cfg(unix)]
#[derive(serde::Serialize)]
struct SocketResponse {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--daemon") {
        match run_daemon(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("carbon-priv-helper daemon: {e}");
                ExitCode::FAILURE
            }
        }
    } else {
        match run_cli(&args) {
            Ok(msg) => {
                if !msg.is_empty() {
                    println!("{msg}");
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("carbon-priv-helper: {e}");
                ExitCode::FAILURE
            }
        }
    }
}

fn run_cli(args: &[String]) -> Result<String, String> {
    let (action, rest) = args
        .split_first()
        .ok_or_else(|| {
            "usage: carbon-priv-helper [--daemon --socket PATH --allowed-uid UID] | <nginx-install-conf|nginx-remove-conf|nginx-reload|waf-install-conf|cron-install-job|cron-remove-job> [--file-name N]"
                .to_string()
        })?;

    match action.as_str() {
        "nginx-install-conf" | "waf-install-conf" | "cron-install-job" => {
            let file_name = file_name_arg(rest)?;
            let mut content = String::new();
            std::io::stdin()
                .take((MAX_CONF_BYTES + 1) as u64)
                .read_to_string(&mut content)
                .map_err(|e| format!("read stdin: {e}"))?;
            dispatch_action(action, Some(&file_name), Some(&content))
        }
        "nginx-remove-conf" | "cron-remove-job" => {
            let file_name = file_name_arg(rest)?;
            dispatch_action(action, Some(&file_name), None)
        }
        "nginx-reload" => dispatch_action(action, None, None),
        other => Err(format!("unknown action: {other}")),
    }
}

fn dispatch_action(
    action: &str,
    file_name: Option<&str>,
    content: Option<&str>,
) -> Result<String, String> {
    match action {
        "nginx-install-conf" => {
            let name = file_name.ok_or_else(|| "missing file_name".to_string())?;
            validate_vhost_file_name(name)?;
            let body = content.ok_or_else(|| "missing content".to_string())?;
            if body.len() > MAX_CONF_BYTES {
                return Err("config content too large".into());
            }
            install_nginx_conf(Path::new(NGINX_CONF_DIR), name, body)?;
            Ok(format!("installed {name}"))
        }
        "nginx-remove-conf" => {
            let name = file_name.ok_or_else(|| "missing file_name".to_string())?;
            validate_vhost_file_name(name)?;
            remove_nginx_conf(Path::new(NGINX_CONF_DIR), name)?;
            Ok(format!("removed {name}"))
        }
        "nginx-reload" => {
            test_nginx()?;
            reload_nginx()?;
            Ok("nginx reloaded".into())
        }
        "waf-install-conf" => {
            let name = file_name.ok_or_else(|| "missing file_name".to_string())?;
            validate_vhost_file_name(name)?;
            let body = content.ok_or_else(|| "missing content".to_string())?;
            if body.len() > MAX_CONF_BYTES {
                return Err("WAF config content too large".into());
            }
            std::fs::create_dir_all(NGINX_WAF_DIR).map_err(|e| format!("mkdir waf dir: {e}"))?;
            install_nginx_conf(Path::new(NGINX_WAF_DIR), name, body)?;
            Ok(format!("installed waf {name}"))
        }
        "cron-install-job" => {
            let name = file_name.ok_or_else(|| "missing file_name".to_string())?;
            validate_cron_file_name(name)?;
            let body = content.ok_or_else(|| "missing content".to_string())?;
            if body.len() > 64 * 1024 {
                return Err("cron job content too large".into());
            }
            if body.contains('\0') {
                return Err("cron job contains NUL byte".into());
            }
            install_atomic_file(Path::new(CRON_D_DIR), name, body, 0o644)?;
            Ok(format!("installed cron job {name}"))
        }
        "cron-remove-job" => {
            let name = file_name.ok_or_else(|| "missing file_name".to_string())?;
            validate_cron_file_name(name)?;
            let path = Path::new(CRON_D_DIR).join(name);
            if path.exists() {
                std::fs::remove_file(&path).map_err(|e| format!("remove cron job: {e}"))?;
            }
            Ok(format!("removed cron job {name}"))
        }
        other => Err(format!("unknown action: {other}")),
    }
}

#[cfg(unix)]
fn run_daemon(args: &[String]) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let mut socket_path = "/run/carbon/priv.sock".to_string();
    let mut allowed_uid: Option<u32> = None;
    let mut allowed_gid: Option<u32> = None;

    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--socket" => {
                socket_path = iter
                    .next()
                    .cloned()
                    .ok_or_else(|| "--socket requires a path".to_string())?;
            }
            "--allowed-uid" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--allowed-uid requires a uid".to_string())?;
                allowed_uid = Some(
                    raw.parse::<u32>()
                        .map_err(|_| format!("invalid --allowed-uid: {raw}"))?,
                );
            }
            "--allowed-gid" => {
                let raw = iter
                    .next()
                    .ok_or_else(|| "--allowed-gid requires a gid".to_string())?;
                allowed_gid = Some(
                    raw.parse::<u32>()
                        .map_err(|_| format!("invalid --allowed-gid: {raw}"))?,
                );
            }
            other => return Err(format!("unknown daemon flag: {other}")),
        }
    }

    let sock = Path::new(&socket_path);
    if !sock.is_absolute() {
        return Err("--socket path must be absolute".into());
    }
    if let Some(parent) = sock.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create socket dir: {e}"))?;
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o755));
    }
    if sock.exists() {
        std::fs::remove_file(sock).map_err(|e| format!("remove stale socket: {e}"))?;
    }

    let listener = UnixListener::bind(sock).map_err(|e| format!("bind {socket_path}: {e}"))?;
    if let Some(gid) = allowed_gid {
        chown_path(&socket_path, 0, gid)?;
    }
    std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o660))
        .map_err(|e| format!("chmod socket: {e}"))?;

    for incoming in listener.incoming() {
        let Ok(stream) = incoming else {
            continue;
        };
        if let Err(e) = handle_client(stream, allowed_uid) {
            eprintln!("carbon-priv-helper: rejected/failed client: {e}");
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn run_daemon(_args: &[String]) -> Result<(), String> {
    Err("daemon mode is only supported on Unix hosts".into())
}

#[cfg(unix)]
fn handle_client(
    mut stream: std::os::unix::net::UnixStream,
    allowed_uid: Option<u32>,
) -> Result<(), String> {
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .ok();
    stream
        .set_write_timeout(Some(std::time::Duration::from_secs(10)))
        .ok();

    let peer_uid = peer_uid(&stream)?;
    if let Some(expected) = allowed_uid {
        if peer_uid != expected && peer_uid != 0 {
            let resp = SocketResponse {
                ok: false,
                message: None,
                error: Some(format!("unauthorized peer uid {peer_uid}")),
            };
            let _ = write_response(&mut stream, &resp);
            return Err(format!(
                "unauthorized peer uid {peer_uid} (expected {expected})"
            ));
        }
    }

    let mut line = String::new();
    let mut reader = BufReader::new(stream.try_clone().map_err(|e| e.to_string())?)
        .take((MAX_REQUEST_BYTES + 1) as u64);
    reader
        .read_line(&mut line)
        .map_err(|e| format!("read request: {e}"))?;
    if line.len() > MAX_REQUEST_BYTES {
        let resp = SocketResponse {
            ok: false,
            message: None,
            error: Some("request too large".into()),
        };
        let _ = write_response(&mut stream, &resp);
        return Err("request too large".into());
    }

    let resp = match serde_json::from_str::<SocketRequest>(line.trim()) {
        Ok(req) => match dispatch_action(
            &req.action,
            req.file_name.as_deref(),
            req.content.as_deref(),
        ) {
            Ok(msg) => SocketResponse {
                ok: true,
                message: Some(msg),
                error: None,
            },
            Err(err) => SocketResponse {
                ok: false,
                message: None,
                error: Some(err),
            },
        },
        Err(e) => SocketResponse {
            ok: false,
            message: None,
            error: Some(format!("invalid JSON request: {e}")),
        },
    };
    write_response(&mut stream, &resp)
}

#[cfg(unix)]
fn write_response(
    stream: &mut std::os::unix::net::UnixStream,
    resp: &SocketResponse,
) -> Result<(), String> {
    let encoded = serde_json::to_string(resp).map_err(|e| e.to_string())?;
    stream
        .write_all(format!("{encoded}\n").as_bytes())
        .map_err(|e| format!("write response: {e}"))?;
    stream.flush().ok();
    Ok(())
}

#[cfg(target_os = "linux")]
fn peer_uid(stream: &std::os::unix::net::UnixStream) -> Result<u32, String> {
    use std::os::unix::io::AsRawFd;
    let fd = stream.as_raw_fd();
    let mut cred = libc::ucred {
        pid: 0,
        uid: u32::MAX,
        gid: u32::MAX,
    };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: getsockopt with SO_PEERCRED reads into a valid ucred struct.
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut cred as *mut libc::ucred).cast(),
            &mut len,
        )
    };
    if rc != 0 {
        return Err(format!(
            "SO_PEERCRED failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(cred.uid)
}

#[cfg(all(unix, not(target_os = "linux")))]
fn peer_uid(_stream: &std::os::unix::net::UnixStream) -> Result<u32, String> {
    Err("SO_PEERCRED is only implemented on Linux".into())
}

#[cfg(unix)]
fn chown_path(path: &str, uid: u32, gid: u32) -> Result<(), String> {
    let c_path =
        std::ffi::CString::new(path).map_err(|_| "socket path contains NUL".to_string())?;
    // SAFETY: c_path is a valid NUL-terminated string.
    let rc = unsafe { libc::chown(c_path.as_ptr(), uid, gid) };
    if rc != 0 {
        return Err(format!(
            "chown {path} failed: {}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

fn file_name_arg(rest: &[String]) -> Result<String, String> {
    let mut iter = rest.iter();
    while let Some(a) = iter.next() {
        if a == "--file-name" {
            return iter
                .next()
                .cloned()
                .ok_or_else(|| "--file-name requires a value".to_string());
        }
    }
    Err("missing --file-name".into())
}

/// Carbon vhost/WAF files are `carbon-<slug>.conf`; never a path or traversal.
fn validate_vhost_file_name(name: &str) -> Result<(), String> {
    let Some(stem) = name
        .strip_prefix("carbon-")
        .and_then(|n| n.strip_suffix(".conf"))
    else {
        return Err("file name must match carbon-<slug>.conf".into());
    };
    validate_slug(stem)?;
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err("path separators are not allowed".into());
    }
    Ok(())
}

/// Carbon cron.d files are `carbon-<slug>` (no extension, per cron.d rules).
fn validate_cron_file_name(name: &str) -> Result<(), String> {
    let Some(stem) = name.strip_prefix("carbon-") else {
        return Err("cron file name must match carbon-<slug>".into());
    };
    validate_slug(stem)?;
    if name.contains('.') || name.contains('/') || name.contains('\\') {
        return Err("cron file name must not contain dots or separators".into());
    }
    Ok(())
}

fn validate_slug(stem: &str) -> Result<(), String> {
    if stem.is_empty() || stem.len() > 80 {
        return Err("invalid slug length".into());
    }
    if !stem
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("slug contains illegal characters".into());
    }
    Ok(())
}

fn install_atomic_file(
    dir: &Path,
    file_name: &str,
    content: &str,
    mode: u32,
) -> Result<PathBuf, String> {
    let path = dir.join(file_name);
    let tmp = dir.join(format!(".{file_name}.tmp"));
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("create temp: {e}"))?;
        f.write_all(content.as_bytes())
            .map_err(|e| format!("write: {e}"))?;
        f.sync_all().ok();
    }
    #[cfg(unix)]
    {
        std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(mode))
            .map_err(|e| format!("chmod: {e}"))?;
    }
    #[cfg(not(unix))]
    let _ = mode;
    std::fs::rename(&tmp, &path).map_err(|e| format!("rename: {e}"))?;
    Ok(path)
}

fn install_nginx_conf(dir: &Path, file_name: &str, content: &str) -> Result<(), String> {
    let path = dir.join(file_name);
    let backup = if path.exists() {
        let bak = dir.join(format!("{file_name}.carbon-bak"));
        std::fs::copy(&path, &bak).map_err(|e| format!("backup failed: {e}"))?;
        Some(bak)
    } else {
        None
    };

    install_atomic_file(dir, file_name, content, 0o644)?;

    if let Err(e) = test_nginx() {
        if let Some(bak) = backup {
            let _ = std::fs::rename(&bak, &path);
        } else {
            let _ = std::fs::remove_file(&path);
        }
        let _ = reload_nginx();
        return Err(format!("nginx -t failed, rolled back: {e}"));
    }
    reload_nginx()?;
    Ok(())
}

fn remove_nginx_conf(dir: &Path, file_name: &str) -> Result<(), String> {
    let path = dir.join(file_name);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("remove: {e}"))?;
    }
    test_nginx()?;
    reload_nginx()?;
    Ok(())
}

fn test_nginx() -> Result<(), String> {
    let out = Command::new("nginx")
        .arg("-t")
        .output()
        .map_err(|e| format!("failed to run nginx -t: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

fn reload_nginx() -> Result<(), String> {
    let sysd = Command::new("systemctl").args(["reload", "nginx"]).output();
    if matches!(sysd, Ok(o) if o.status.success()) {
        return Ok(());
    }
    let direct = Command::new("nginx").args(["-s", "reload"]).output();
    match direct {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "nginx reload failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("nginx reload could not run: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::{validate_cron_file_name, validate_vhost_file_name};

    #[test]
    fn accepts_generated_names() {
        assert!(validate_vhost_file_name("carbon-golden.conf").is_ok());
        assert!(validate_vhost_file_name("carbon-my_app-2.conf").is_ok());
        assert!(validate_cron_file_name("carbon-backup_daily").is_ok());
    }

    #[test]
    fn rejects_traversal_and_foreign_names() {
        assert!(validate_vhost_file_name("carbon-../x.conf").is_err());
        assert!(validate_vhost_file_name("../carbon-x.conf").is_err());
        assert!(validate_vhost_file_name("/etc/nginx/carbon-x.conf").is_err());
        assert!(validate_vhost_file_name("carbon-x").is_err());
        assert!(validate_vhost_file_name("carbon-.conf").is_err());
        assert!(validate_vhost_file_name("other.conf").is_err());
        assert!(validate_vhost_file_name("carbon-x.conf.bak").is_err());
        assert!(validate_cron_file_name("carbon-job.conf").is_err());
        assert!(validate_cron_file_name("carbon-../evil").is_err());
        assert!(validate_cron_file_name("other-job").is_err());
    }
}
