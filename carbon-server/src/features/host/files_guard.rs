//! Path-safety, protected-root, and archive validation guards.
//! Extracted from `host/files.rs`.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub fn is_safe_path(p: &Path) -> bool {
    let s = p.to_string_lossy();
    s.starts_with('/')
        && !p
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
}

/// Resolve symlinks (of the path itself, or its parent for not-yet-existing
/// targets) so protected-path checks can't be bypassed with a symlink.
///
/// For a dangling symlink `fs::canonicalize` fails; follow `read_link` manually
/// (bounded) so a write through that link to a not-yet-existing protected
/// target is still recognised as protected.
pub fn canonical_or_parent(p: &Path) -> PathBuf {
    if let Ok(c) = fs::canonicalize(p) {
        return c;
    }
    let mut current = p.to_path_buf();
    for _ in 0..16 {
        let is_link = fs::symlink_metadata(&current)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false);
        if !is_link {
            break;
        }
        let Ok(target) = fs::read_link(&current) else {
            break;
        };
        current = if target.is_absolute() {
            target
        } else {
            current
                .parent()
                .unwrap_or_else(|| Path::new("/"))
                .join(target)
        };
        if let Ok(c) = fs::canonicalize(&current) {
            return c;
        }
    }
    match (current.parent(), current.file_name()) {
        (Some(parent), Some(name)) => match fs::canonicalize(parent) {
            Ok(c) => c.join(name),
            Err(_) => current,
        },
        _ => current,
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

/// Read-side deny-list (`Phase 2` security audit): secret-bearing host files,
/// the panel state directory (tokens, secret key, undo snapshots, audit log),
/// backup archives, and virtual filesystems may not be read, searched,
/// downloaded, or archived through the file API.
const READ_PROTECTED_PREFIX: &[&str] = &[
    "/proc",
    "/sys",
    "/dev",
    "/etc/ssl/private",
    "/etc/letsencrypt",
    "/root/.ssh",
    "/root/.aws",
    "/root/.gnupg",
    "/root/.docker",
    "/root/.kube",
];

const READ_PROTECTED_EXACT: &[&str] = &[
    "/etc/shadow",
    "/etc/gshadow",
    "/etc/sudoers",
    "/root/.netrc",
    "/root/.bash_history",
    "/root/.mysql_history",
    "/root/.psql_history",
];

fn is_read_protected_str(trimmed: &str) -> bool {
    if READ_PROTECTED_EXACT.contains(&trimmed) {
        return true;
    }
    if READ_PROTECTED_PREFIX
        .iter()
        .any(|root| path_is_or_under(trimmed, root))
    {
        return true;
    }
    let cfg_dir = crate::platform::paths::config_dir();
    let cfg_trimmed = normalize_for_protected(&cfg_dir.to_string_lossy());
    if cfg_trimmed != "/" && path_is_or_under(trimmed, &cfg_trimmed) {
        return true;
    }
    let backups = crate::platform::paths::data_dir().join("backups");
    let backups_trimmed = normalize_for_protected(&backups.to_string_lossy());
    backups_trimmed != "/" && path_is_or_under(trimmed, &backups_trimmed)
}

pub fn is_read_protected(p: &Path) -> bool {
    let canonical = canonical_or_parent(p);
    is_read_protected_str(&normalize_for_protected(&canonical.to_string_lossy()))
        || is_read_protected_str(&normalize_for_protected(&p.to_string_lossy()))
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
pub(super) fn validate_archive_before_extract(src: &str, is_zip: bool) -> Result<(), String> {
    if is_zip {
        // Fail closed: use the authoritative listing tools only (no fragile
        // stdout reformatting fallback) and require both to succeed.
        let names_out = Command::new("unzip")
            .args(["-Z1", src])
            .output()
            .map_err(|e| format!("cannot list zip archive (is unzip installed?): {e}"))?;
        if !names_out.status.success() {
            return Err("archive is not a readable zip".to_string());
        }
        let names: Vec<String> = String::from_utf8_lossy(&names_out.stdout)
            .lines()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if names.len() > 10_000 {
            return Err("archive has too many entries (max 10000)".to_string());
        }
        if !archive_names_safe(&names) {
            return Err("archive contains unsafe paths; refusing to extract".to_string());
        }
        // `zipinfo` (short form) prints permission strings; symlink entries
        // start with `l`. A missing/failed zipinfo means we cannot prove the
        // archive is link-free, so refuse it.
        let verbose = Command::new("zipinfo")
            .arg(src)
            .output()
            .map_err(|e| format!("cannot inspect zip entries (is zipinfo installed?): {e}"))?;
        if !verbose.status.success() {
            return Err("archive is not a readable zip".to_string());
        }
        if String::from_utf8_lossy(&verbose.stdout)
            .lines()
            .any(|l| l.starts_with('l'))
        {
            return Err("archive contains symlink entries; refusing to extract".to_string());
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
