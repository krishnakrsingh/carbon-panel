//! Centralised, env-overridable locations for the panel's on-disk state.
//!
//! Every JSON state file (auth config, MCP tokens, cron jobs, deploy pipelines,
//! Cloudflare config, activity log) lives under one directory. It defaults to
//! the production `/etc/carbon-panel`, but may be relocated with the
//! `CARBON_CONFIG_DIR` environment variable so the panel can run as a non-root
//! user or on a development machine.
//!
//! Bulk data (compose stacks, backups, site docroots) lives under the *data*
//! dir (`CARBON_DATA_DIR`). Production installs use `/var/lib/carbon/data`
//! (created by the installer); legacy installs used
//! `/home/arduino/server-data`, which is still honoured when it exists so
//! upgrades don't orphan state. Otherwise the panel falls back to
//! `$HOME/server-data` — no board-specific hardcoding.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;

/// Production location of the panel state directory.
pub const DEFAULT_CONFIG_DIR: &str = "/etc/carbon-panel";

/// Production location of bulk data (compose stacks, backups, sites).
pub const DEFAULT_DATA_DIR: &str = "/var/lib/carbon/data";

static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();
static DATA_DIR: OnceLock<PathBuf> = OnceLock::new();
static HOME_DIR: OnceLock<PathBuf> = OnceLock::new();

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var(var)
        .ok()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

/// The directory holding the panel's state files.
pub fn config_dir() -> &'static PathBuf {
    CONFIG_DIR.get_or_init(|| {
        env_dir("CARBON_CONFIG_DIR").unwrap_or_else(|| PathBuf::from(DEFAULT_CONFIG_DIR))
    })
}

/// Absolute path to a state file inside [`config_dir`].
pub fn config_file(name: &str) -> PathBuf {
    config_dir().join(name)
}

/// Operator home: `$HOME`, else the legacy board home if present, else `/`.
pub fn home_dir() -> &'static PathBuf {
    HOME_DIR.get_or_init(|| {
        env_dir("HOME").unwrap_or_else(|| {
            let legacy = PathBuf::from("/home/arduino");
            if legacy.exists() {
                legacy
            } else {
                PathBuf::from("/")
            }
        })
    })
}

pub fn default_home_string() -> String {
    home_dir().to_string_lossy().into_owned()
}

/// Bulk-data root: compose stacks, backups, deploys, site docroots.
pub fn data_dir() -> &'static PathBuf {
    DATA_DIR.get_or_init(|| {
        if let Some(d) = env_dir("CARBON_DATA_DIR") {
            return d;
        }
        let legacy = PathBuf::from("/home/arduino/server-data");
        if legacy.exists() {
            return legacy;
        }
        // Standard installer-managed location. Only selected when the parent
        // directory exists (the installer creates it with the right owner) so
        // local dev/unit tests keep using $HOME/server-data.
        let standard = PathBuf::from(DEFAULT_DATA_DIR);
        if standard
            .parent()
            .map(|p| p.exists())
            .unwrap_or(false)
        {
            return standard;
        }
        home_dir().join("server-data")
    })
}

pub fn compose_dir() -> PathBuf {
    data_dir().join("compose")
}

pub fn backup_dir() -> PathBuf {
    data_dir().join("backups")
}

pub fn sites_root_dir() -> PathBuf {
    // Legacy installs kept docroots at /home/arduino/sites; data_dir() already
    // resolves to /home/arduino/server-data there, whose parent holds sites/.
    // Prefer the legacy sibling when the legacy data dir is in use.
    let legacy_sites = PathBuf::from("/home/arduino/sites");
    if data_dir() == &PathBuf::from("/home/arduino/server-data") && legacy_sites.exists() {
        return legacy_sites;
    }
    data_dir().join("sites")
}

/// Fixed POSIX path nginx serves ACME HTTP-01 challenges from. Generated
/// vhosts always target nginx on Linux, so this is a literal path even when
/// the server is compiled/tested elsewhere. Overridable via
/// `CARBON_ACME_WEBROOT` (must match between the writer and nginx config).
pub const DEFAULT_ACME_WEBROOT_NGINX: &str = "/var/lib/carbon/acme-webroot";

/// nginx-facing `root` for the ACME challenge location (POSIX path string).
pub fn acme_webroot_nginx_path() -> String {
    env_dir("CARBON_ACME_WEBROOT")
        .map(|p| p.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_ACME_WEBROOT_NGINX.to_string())
}

/// Filesystem location the ACME writer drops challenge tokens into. On Linux
/// this equals [`acme_webroot_nginx_path`]; on other OSes (unit tests) it
/// falls back to a temp directory because the POSIX path is not writable.
pub fn acme_webroot_dir() -> PathBuf {
    #[cfg(unix)]
    {
        PathBuf::from(acme_webroot_nginx_path())
    }
    #[cfg(not(unix))]
    {
        env_dir("CARBON_ACME_WEBROOT")
            .unwrap_or_else(|| std::env::temp_dir().join("carbon-acme-webroot"))
    }
}

pub fn deploy_base_dir() -> PathBuf {
    compose_dir().join("deploys")
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[cfg(any(unix, test))]
fn is_private_path(path: &std::path::Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    path.extension()
        .map(|e| e == "json" || e == "redb")
        .unwrap_or(false)
        || name.contains("key")
        || name.contains("secret")
        || name.contains("token")
        || name == "authorized_keys"
        || name == ".env"
}

/// Write `data` to `path` atomically: temp file in the same directory, fsync,
/// rename over the target, fsync the directory. A crash or power loss can
/// never leave a truncated state file behind — readers see the old complete
/// file or the new complete file. Private state files (`.json`, keys, tokens)
/// are written `0600`; everything else keeps the target's previous mode or
/// `0644`.
pub fn atomic_write(path: &std::path::Path, data: impl AsRef<[u8]>) -> Result<(), String> {
    let data = data.as_ref();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let seq = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.tmp{}-{}",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        std::process::id(),
        seq
    );
    let tmp = path.with_file_name(tmp_name);

    let write_result = (|| -> Result<(), String> {
        use std::io::Write;
        let mut f = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = if is_private_path(path) {
                0o600
            } else if let Ok(meta) = std::fs::metadata(path) {
                meta.permissions().mode() & 0o777
            } else {
                0o644
            };
            if let Err(e) = f.set_permissions(std::fs::Permissions::from_mode(mode)) {
                crate::core::log::error(
                    "paths",
                    &format!("failed to set mode {mode:o} on {}: {e}", tmp.display()),
                );
            }
        }
        f.write_all(data).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        Ok(())
    })();

    if let Err(e) = write_result {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })?;
    // fsync the directory so the rename itself survives a crash.
    #[cfg(unix)]
    if let Some(parent) = path.parent() {
        if let Ok(dir) = std::fs::File::open(parent) {
            let _ = dir.sync_all();
        }
    }
    Ok(())
}

/// Return a process-scoped mutex keyed by `name` for serializing in-process
/// read-modify-write sequences on a logical state file. Centralizes lock
/// ownership in `platform::paths` instead of scattered `static Mutex<()>`
/// globals across feature modules.
pub fn named_lock(name: &str) -> std::sync::Arc<std::sync::Mutex<()>> {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .entry(name.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

/// Acquire an advisory exclusive lock on a sibling `.lock` file while `f`
/// runs. Prevents cross-process lost updates between the running daemon and
/// CLI subcommands (`carbon mcp-token …`) that share JSON state files.
pub fn with_file_lock<T>(
    path: &std::path::Path,
    f: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let lock_path = path.with_file_name(format!(
            ".{}.lock",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        ));
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&lock_path)
            .map_err(|e| e.to_string())?;
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
        if rc != 0 {
            return Err(format!(
                "failed to lock {}: {}",
                lock_path.display(),
                std::io::Error::last_os_error()
            ));
        }
        let result = f();
        let _ = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
        result
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        f()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_file_lock_runs_closure_and_propagates_result() {
        let dir = std::env::temp_dir().join(format!("carbon-lock-test-{}", std::process::id()));
        let path = dir.join("state.json");
        let out = with_file_lock(&path, || Ok::<_, String>(42)).unwrap();
        assert_eq!(out, 42);
        let err = with_file_lock(&path, || Err::<(), _>("boom".to_string())).unwrap_err();
        assert_eq!(err, "boom");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_replaces_and_preserves() {
        let dir = std::env::temp_dir().join(format!("carbon-paths-test-{}", std::process::id()));
        let path = dir.join("state.json");
        atomic_write(&path, b"{\"a\":1}").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"a\":1}");
        atomic_write(&path, b"{\"a\":2-longer}").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"{\"a\":2-longer}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn private_detection() {
        assert!(is_private_path(std::path::Path::new("config.json")));
        assert!(is_private_path(std::path::Path::new("state.redb")));
        assert!(is_private_path(std::path::Path::new("/x/server.key")));
        assert!(!is_private_path(std::path::Path::new("/x/index.html")));
    }
}
