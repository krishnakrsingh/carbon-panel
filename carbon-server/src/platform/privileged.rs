//! Privilege-separation broker.
//!
//! The panel historically runs as root and shells out to Docker/Nginx/systemd.
//! Phase 2 introduces an optional hardened deployment where the `carbon`
//! service runs as an unprivileged user. Operations that genuinely require
//! root (today: writing `/etc/nginx` vhosts and reloading Nginx) are delegated
//! to a narrow, allowlisted root helper (`carbon-priv-helper`) over sudo.
//!
//! The root deployment path is unchanged: when the server already runs as root
//! (or on non-Unix dev machines), callers perform the operation directly.
//!
//! Note: this is the foundation of privilege separation. Docker access is
//! granted via the `docker` group; remaining root writes (WAF include files,
//! `/etc/cron.d`, package installs) are migrated incrementally and documented
//! in `docs/SECURITY.md`.

use std::io::Write;
use std::process::{Command, Stdio};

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

/// Absolute path of the installed root helper.
pub fn helper_path() -> String {
    std::env::var("CARBON_PRIV_HELPER")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/libexec/carbon-priv-helper".to_string())
}

/// Validate a vhost file name: exactly the names Carbon itself generates,
/// never a path or traversal.
pub fn valid_vhost_file_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix("carbon-") else {
        return false;
    };
    let Some(stem) = rest.strip_suffix(".conf") else {
        return false;
    };
    !stem.is_empty()
        && stem.len() <= 80
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn run_helper(args: &[&str], stdin: Option<&str>) -> Result<(), String> {
    let helper = helper_path();
    let mut child = Command::new("sudo")
        .arg("-n") // non-interactive: fail instead of prompting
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
/// Only used in the non-root hardened deployment.
pub fn nginx_install_conf(file_name: &str, content: &str) -> Result<(), String> {
    if !valid_vhost_file_name(file_name) {
        return Err("refusing privileged install: invalid vhost file name".into());
    }
    if content.len() > 2 * 1024 * 1024 {
        return Err("vhost content exceeds 2 MiB".into());
    }
    run_helper(
        &["nginx-install-conf", "--file-name", file_name],
        Some(content),
    )
}

/// Remove a Nginx vhost through the root helper.
pub fn nginx_remove_conf(file_name: &str) -> Result<(), String> {
    if !valid_vhost_file_name(file_name) {
        return Err("refusing privileged remove: invalid vhost file name".into());
    }
    run_helper(&["nginx-remove-conf", "--file-name", file_name], None)
}

/// Test and reload Nginx through the root helper.
pub fn nginx_reload() -> Result<(), String> {
    run_helper(&["nginx-reload"], None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vhost_file_name_validation() {
        assert!(valid_vhost_file_name("carbon-golden.conf"));
        assert!(valid_vhost_file_name("carbon-my_app-2.conf"));
        assert!(!valid_vhost_file_name("carbon-../etc/passwd.conf"));
        assert!(!valid_vhost_file_name("../carbon-x.conf"));
        assert!(!valid_vhost_file_name("carbon-x"));
        assert!(!valid_vhost_file_name("other-x.conf"));
        assert!(!valid_vhost_file_name("carbon-.conf"));
        assert!(!valid_vhost_file_name("carbon-x.conf.bak"));
    }
}
