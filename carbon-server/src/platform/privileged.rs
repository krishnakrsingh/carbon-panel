//! Privilege-separation broker.
//!
//! In the hardened deployment the `carbon` service runs as an unprivileged
//! user with `NoNewPrivileges=true` and `RestrictSUIDSGID=true`. Those
//! systemd flags block setuid `sudo`, so privileged host mutations (Nginx
//! vhosts, WAF includes, `/etc/cron.d` jobs) are sent over a root-owned Unix
//! domain socket (`/run/carbon/priv.sock`) to `carbon-priv-helper --daemon`,
//! which verifies the caller's UID with `SO_PEERCRED`.
//!
//! Legacy `sudo -n` remains available only when `CARBON_PRIV_TRANSPORT=sudo`
//! is explicitly configured. When the server already runs as root (or on
//! non-Unix dev hosts), callers perform the operation directly.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(unix)]
use serde::{Deserialize, Serialize};

#[cfg(unix)]
#[derive(Serialize)]
struct SocketRequest<'a> {
    action: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    file_name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<&'a str>,
}

#[cfg(unix)]
#[derive(Deserialize)]
struct SocketResponse {
    ok: bool,
    #[serde(default)]
    error: Option<String>,
}

/// True when the server process is running with UID 0.
pub fn is_root() -> bool {
    #[cfg(unix)]
    {
        // SAFETY: geteuid is a harmless read-only syscall.
        unsafe { libc::geteuid() == 0 }
    }
    #[cfg(not(unix))]
    {
        // No privilege separation on Windows dev hosts; preserve direct path.
        true
    }
}

/// True when privileged host operations must go through the root helper.
pub fn uses_helper() -> bool {
    cfg!(unix) && !is_root()
}

/// Unix socket path for `carbon-priv-helper --daemon`.
pub fn socket_path() -> String {
    std::env::var("CARBON_PRIV_SOCKET")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/run/carbon/priv.sock".to_string())
}

/// Absolute path of the installed root helper (used by explicit sudo fallback).
pub fn helper_path() -> String {
    std::env::var("CARBON_PRIV_HELPER")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/libexec/carbon-priv-helper".to_string())
}

/// Validate a vhost/WAF file name: exactly the names Carbon itself generates,
/// never a path or traversal.
pub fn valid_vhost_file_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("carbon-") else {
        return false;
    };
    let Some(stem) = rest.strip_suffix(".conf") else {
        return false;
    };
    valid_slug(stem)
}

/// Validate a `/etc/cron.d` file name: `carbon-<slug>` with no dots.
pub fn valid_cron_file_name(name: &str) -> bool {
    let Some(stem) = name.strip_prefix("carbon-") else {
        return false;
    };
    valid_slug(stem) && !name.contains('.')
}

fn valid_slug(stem: &str) -> bool {
    !stem.is_empty()
        && stem.len() <= 80
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn call_helper(action: &str, file_name: Option<&str>, content: Option<&str>) -> Result<(), String> {
    let explicit_sudo = std::env::var("CARBON_PRIV_TRANSPORT")
        .ok()
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("sudo"));
    if !explicit_sudo {
        let sock = socket_path();
        if Path::new(&sock).exists() {
            return call_socket(&sock, action, file_name, content);
        }
        return Err(format!(
            "privileged helper socket '{sock}' not found (start carbon-priv-helper.service; sudo fallback is disabled under NoNewPrivileges=true unless CARBON_PRIV_TRANSPORT=sudo)"
        ));
    }

    let mut args = vec![action];
    if let Some(name) = file_name {
        args.push("--file-name");
        args.push(name);
    }
    run_sudo_helper(&args, content)
}

#[cfg(unix)]
fn call_socket(
    sock: &str,
    action: &str,
    file_name: Option<&str>,
    content: Option<&str>,
) -> Result<(), String> {
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(sock)
        .map_err(|e| format!("failed to connect to privileged helper socket '{sock}': {e}"))?;
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(30)))
        .ok();
    stream
        .set_write_timeout(Some(std::time::Duration::from_secs(10)))
        .ok();
    let payload = serde_json::to_string(&SocketRequest {
        action,
        file_name,
        content,
    })
    .map_err(|e| format!("encode helper request: {e}"))?;
    stream
        .write_all(format!("{payload}\n").as_bytes())
        .map_err(|e| format!("send helper request: {e}"))?;
    stream.flush().ok();

    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|e| format!("read helper response: {e}"))?;
    let resp: SocketResponse =
        serde_json::from_str(line.trim()).map_err(|e| format!("invalid helper response: {e}"))?;
    if resp.ok {
        Ok(())
    } else {
        Err(format!(
            "privileged helper {action} failed: {}",
            resp.error.unwrap_or_else(|| "unknown error".into())
        ))
    }
}

#[cfg(not(unix))]
fn call_socket(
    _sock: &str,
    _action: &str,
    _file_name: Option<&str>,
    _content: Option<&str>,
) -> Result<(), String> {
    Err("privileged Unix socket helper is only supported on Unix hosts".into())
}

fn run_sudo_helper(args: &[&str], stdin: Option<&str>) -> Result<(), String> {
    let helper = helper_path();
    let mut child = Command::new("sudo")
        .arg("-n")
        .arg(&helper)
        .args(args)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to spawn privileged helper via sudo: {e}"))?;
    if let Some(content) = stdin {
        if let Some(mut input) = child.stdin.take() {
            input
                .write_all(content.as_bytes())
                .map_err(|e| format!("helper stdin write failed: {e}"))?;
        }
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("helper wait failed: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "privileged helper {} failed: {}",
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Install (write + validate + reload) a Nginx vhost through the root helper.
pub fn nginx_install_conf(file_name: &str, content: &str) -> Result<(), String> {
    if !valid_vhost_file_name(file_name) {
        return Err("refusing privileged install: invalid vhost file name".into());
    }
    if content.len() > 2 * 1024 * 1024 {
        return Err("vhost content exceeds 2 MiB".into());
    }
    call_helper("nginx-install-conf", Some(file_name), Some(content))
}

/// Remove a Nginx vhost through the root helper.
pub fn nginx_remove_conf(file_name: &str) -> Result<(), String> {
    if !valid_vhost_file_name(file_name) {
        return Err("refusing privileged remove: invalid vhost file name".into());
    }
    call_helper("nginx-remove-conf", Some(file_name), None)
}

/// Test and reload Nginx through the root helper.
pub fn nginx_reload() -> Result<(), String> {
    call_helper("nginx-reload", None, None)
}

/// Install a WAF include file under `/etc/nginx/carbon-waf/` via the root helper.
#[allow(dead_code)]
pub fn waf_install_conf(file_name: &str, content: &str) -> Result<(), String> {
    if !valid_vhost_file_name(file_name) {
        return Err("refusing privileged WAF install: invalid file name".into());
    }
    if content.len() > 2 * 1024 * 1024 {
        return Err("WAF config content exceeds 2 MiB".into());
    }
    call_helper("waf-install-conf", Some(file_name), Some(content))
}

/// Install a cron.d entry via the root helper.
#[allow(dead_code)]
pub fn cron_install_job(file_name: &str, content: &str) -> Result<(), String> {
    if !valid_cron_file_name(file_name) {
        return Err("refusing privileged cron install: invalid file name".into());
    }
    if content.len() > 64 * 1024 {
        return Err("cron job content exceeds 64 KiB".into());
    }
    call_helper("cron-install-job", Some(file_name), Some(content))
}

/// Remove a cron.d entry via the root helper.
#[allow(dead_code)]
pub fn cron_remove_job(file_name: &str) -> Result<(), String> {
    if !valid_cron_file_name(file_name) {
        return Err("refusing privileged cron remove: invalid file name".into());
    }
    call_helper("cron-remove-job", Some(file_name), None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vhost_and_cron_file_name_validation() {
        assert!(valid_vhost_file_name("carbon-golden.conf"));
        assert!(valid_vhost_file_name("carbon-my_app-2.conf"));
        assert!(!valid_vhost_file_name("carbon-../etc/passwd.conf"));
        assert!(!valid_vhost_file_name("../carbon-x.conf"));
        assert!(!valid_vhost_file_name("carbon-x"));
        assert!(!valid_vhost_file_name("other-x.conf"));
        assert!(!valid_vhost_file_name("carbon-.conf"));
        assert!(!valid_vhost_file_name("carbon-x.conf.bak"));

        assert!(valid_cron_file_name("carbon-backup_daily"));
        assert!(!valid_cron_file_name("carbon-job.conf"));
        assert!(!valid_cron_file_name("carbon-../evil"));
        assert!(!valid_cron_file_name("other-job"));
    }
}
