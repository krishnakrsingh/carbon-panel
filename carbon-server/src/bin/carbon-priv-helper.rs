//! carbon-priv-helper — narrow privileged operations for Carbon Panel.
//!
//! In the hardened deployment the `carbon` service runs as an unprivileged
//! user. The ONLY root operations it delegates here are Nginx vhost
//! install/remove/reload. The binary is intended to be invoked through a
//! sudoers entry that permits the `carbon` user to run exactly this helper:
//!
//! ```sudoers
//! carbon ALL=(root) NOPASSWD: /usr/local/libexec/carbon-priv-helper
//! ```
//!
//! Every argument is validated; file names are Carbon-generated slugs only;
//! content arrives on stdin and is size-capped; `nginx -t` gates every reload
//! and a failed install rolls the file back.
//!
//! This binary intentionally depends only on `std` (it is the trust boundary).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const NGINX_CONF_DIR: &str = "/etc/nginx/conf.d";
const MAX_CONF_BYTES: usize = 2 * 1024 * 1024;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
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

fn run(args: &[String]) -> Result<String, String> {
    let (action, rest) = args
        .split_first()
        .ok_or_else(|| "usage: carbon-priv-helper <nginx-install-conf|nginx-remove-conf|nginx-reload> [--file-name N]".to_string())?;

    match action.as_str() {
        "nginx-install-conf" => {
            let file_name = file_name_arg(rest)?;
            validate_file_name(&file_name)?;
            let mut content = String::new();
            std::io::stdin()
                .take((MAX_CONF_BYTES + 1) as u64)
                .read_to_string(&mut content)
                .map_err(|e| format!("read stdin: {e}"))?;
            if content.len() > MAX_CONF_BYTES {
                return Err("config content too large".into());
            }
            install_conf(&file_name, &content)?;
            Ok(format!("installed {file_name}"))
        }
        "nginx-remove-conf" => {
            let file_name = file_name_arg(rest)?;
            validate_file_name(&file_name)?;
            remove_conf(&file_name)?;
            Ok(format!("removed {file_name}"))
        }
        "nginx-reload" => {
            test_nginx()?;
            reload_nginx()?;
            Ok("nginx reloaded".into())
        }
        other => Err(format!("unknown action: {other}")),
    }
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

/// Carbon vhost files are `carbon-<slug>.conf`; never a path or traversal.
fn validate_file_name(name: &str) -> Result<(), String> {
    let Some(stem) = name
        .strip_prefix("carbon-")
        .and_then(|n| n.strip_suffix(".conf"))
    else {
        return Err("file name must match carbon-<slug>.conf".into());
    };
    if stem.is_empty() || stem.len() > 80 {
        return Err("invalid vhost slug length".into());
    }
    if !stem
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("vhost slug contains illegal characters".into());
    }
    if name.contains("..") || name.contains('/') || name.contains('\\') {
        return Err("path separators are not allowed".into());
    }
    Ok(())
}

fn conf_path(file_name: &str) -> PathBuf {
    Path::new(NGINX_CONF_DIR).join(file_name)
}

fn install_conf(file_name: &str, content: &str) -> Result<(), String> {
    let path = conf_path(file_name);
    let backup = if path.exists() {
        let bak = path.with_extension("conf.carbon-bak");
        std::fs::copy(&path, &bak).map_err(|e| format!("backup failed: {e}"))?;
        Some(bak)
    } else {
        None
    };

    // Atomic-ish write: temp file in the same dir, then rename.
    let tmp = path.with_extension("conf.tmp");
    {
        let mut f = std::fs::File::create(&tmp).map_err(|e| format!("create temp: {e}"))?;
        f.write_all(content.as_bytes())
            .map_err(|e| format!("write: {e}"))?;
        f.sync_all().ok();
    }
    #[cfg(unix)]
    {
        std::fs::set_permissions(&tmp, std::os::unix::fs::PermissionsExt::from_mode(0o644))
            .map_err(|e| format!("chmod: {e}"))?;
    }
    std::fs::rename(&tmp, &path).map_err(|e| format!("rename: {e}"))?;

    if let Err(e) = test_nginx() {
        // Roll back to the previous file so a bad config never blocks nginx.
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

fn remove_conf(file_name: &str) -> Result<(), String> {
    let path = conf_path(file_name);
    if path.exists() {
        std::fs::remove_file(&path).map_err(|e| format!("remove: {e}"))?;
    }
    // Removing a Carbon site should not make the remaining config invalid, but
    // test before reload and surface any error (do not restore automatically:
    // the operator asked for removal).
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
    use super::validate_file_name;

    #[test]
    fn accepts_generated_names() {
        assert!(validate_file_name("carbon-golden.conf").is_ok());
        assert!(validate_file_name("carbon-my_app-2.conf").is_ok());
    }

    #[test]
    fn rejects_traversal_and_foreign_names() {
        assert!(validate_file_name("carbon-../x.conf").is_err());
        assert!(validate_file_name("../carbon-x.conf").is_err());
        assert!(validate_file_name("/etc/nginx/carbon-x.conf").is_err());
        assert!(validate_file_name("carbon-x").is_err());
        assert!(validate_file_name("carbon-.conf").is_err());
        assert!(validate_file_name("other.conf").is_err());
        assert!(validate_file_name("carbon-x.conf.bak").is_err());
    }
}
