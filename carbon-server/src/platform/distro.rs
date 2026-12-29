//! Distro & firewall engine abstraction (`ARC-02` phase 1).
//!
//! Carbon Panel officially targets **Ubuntu 22.04 / 24.04 LTS** (`x86_64` and
//! `arm64`). Package manager and firewall engine detection helpers are kept
//! intact for cross-platform development and safe degradation on other hosts
//! (env overrides `CARBON_PKG_MANAGER` / `CARBON_FIREWALL` win for testing).

use serde::Serialize;
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OsSupport {
    pub id: String,
    pub version: String,
    pub pretty_name: String,
    pub ubuntu_supported: bool,
    pub support_tier: &'static str,
}

/// Parse `/etc/os-release` key=value lines into [`OsSupport`]. Pure helper.
pub fn parse_os_release(raw: &str) -> OsSupport {
    let mut id = String::new();
    let mut version = String::new();
    let mut pretty = String::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let val = v.trim().trim_matches('"').trim_matches('\'').to_string();
        match k.trim() {
            "ID" => id = val.to_ascii_lowercase(),
            "VERSION_ID" => version = val,
            "PRETTY_NAME" => pretty = val,
            _ => {}
        }
    }
    if id.is_empty() {
        id = "unknown".to_string();
    }
    if pretty.is_empty() {
        pretty = if version.is_empty() {
            id.clone()
        } else {
            format!("{id} {version}")
        };
    }
    let ubuntu_supported = id == "ubuntu";
    let support_tier = if ubuntu_supported {
        "official"
    } else if id == "debian" {
        "best-effort"
    } else {
        "unsupported"
    };
    OsSupport {
        id,
        version,
        pretty_name: pretty,
        ubuntu_supported,
        support_tier,
    }
}

/// Detect the current host OS support tier from `/etc/os-release`.
pub fn detect_os_support() -> OsSupport {
    match std::fs::read_to_string("/etc/os-release") {
        Ok(raw) => parse_os_release(&raw),
        Err(_) => OsSupport {
            id: std::env::consts::OS.to_string(),
            version: String::new(),
            pretty_name: std::env::consts::OS.to_string(),
            ubuntu_supported: false,
            support_tier: "unsupported",
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PkgManager {
    Apt,
    Dnf,
    Yum,
    Apk,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum FirewallEngine {
    Iptables,
    Nftables,
    Ufw,
    Firewalld,
    None,
}

fn have(program: &str) -> bool {
    Command::new(program)
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn detect_pkg_manager() -> PkgManager {
    if let Ok(v) = std::env::var("CARBON_PKG_MANAGER") {
        match v.trim().to_ascii_lowercase().as_str() {
            "apt" => return PkgManager::Apt,
            "dnf" => return PkgManager::Dnf,
            "yum" => return PkgManager::Yum,
            "apk" => return PkgManager::Apk,
            _ => {}
        }
    }
    // Most specific first: yum is a dnf shim on modern RHEL, so probe dnf
    // before yum; apk only exists on Alpine.
    if have("apt-get") {
        PkgManager::Apt
    } else if have("dnf") {
        PkgManager::Dnf
    } else if have("yum") {
        PkgManager::Yum
    } else if have("apk") {
        PkgManager::Apk
    } else {
        PkgManager::Apt // last resort; operations will fail with a clear error
    }
}

pub fn detect_firewall() -> FirewallEngine {
    if let Ok(v) = std::env::var("CARBON_FIREWALL") {
        match v.trim().to_ascii_lowercase().as_str() {
            "iptables" => return FirewallEngine::Iptables,
            "nftables" => return FirewallEngine::Nftables,
            "ufw" => return FirewallEngine::Ufw,
            "firewalld" => return FirewallEngine::Firewalld,
            "none" => return FirewallEngine::None,
            _ => {}
        }
    }
    if have("firewall-cmd") {
        FirewallEngine::Firewalld
    } else if have("ufw") {
        FirewallEngine::Ufw
    } else if have("nft") {
        FirewallEngine::Nftables
    } else if have("iptables") {
        FirewallEngine::Iptables
    } else {
        FirewallEngine::None
    }
}

/// One refresh-index command per manager. Returns `(program, args)`.
pub fn refresh_index_cmd() -> (&'static str, Vec<&'static str>) {
    match detect_pkg_manager() {
        PkgManager::Apt => ("apt-get", vec!["update"]),
        PkgManager::Dnf => ("dnf", vec!["check-update"]),
        PkgManager::Yum => ("yum", vec!["check-update"]),
        PkgManager::Apk => ("apk", vec!["update"]),
    }
}

/// One "list upgradable" command per manager.
pub fn list_upgradable_cmd() -> (&'static str, Vec<&'static str>) {
    match detect_pkg_manager() {
        PkgManager::Apt => ("apt", vec!["list", "--upgradable"]),
        PkgManager::Dnf => ("dnf", vec!["-q", "check-update"]),
        PkgManager::Yum => ("yum", vec!["-q", "check-update"]),
        PkgManager::Apk => ("apk", vec!["version", "-l", "<"]),
    }
}

/// Install command: `[-y] install <pkg>`.
pub fn install_cmd(pkg: &str) -> (&'static str, Vec<String>) {
    match detect_pkg_manager() {
        PkgManager::Apt => ("apt-get", vec!["install".into(), "-y".into(), pkg.into()]),
        PkgManager::Dnf => ("dnf", vec!["install".into(), "-y".into(), pkg.into()]),
        PkgManager::Yum => ("yum", vec!["install".into(), "-y".into(), pkg.into()]),
        PkgManager::Apk => ("apk", vec!["add".into(), pkg.into()]),
    }
}

/// Remove command: `[-y] remove <pkg>`.
pub fn remove_cmd(pkg: &str) -> (&'static str, Vec<String>) {
    match detect_pkg_manager() {
        PkgManager::Apt => ("apt-get", vec!["remove".into(), "-y".into(), pkg.into()]),
        PkgManager::Dnf => ("dnf", vec!["remove".into(), "-y".into(), pkg.into()]),
        PkgManager::Yum => ("yum", vec!["remove".into(), "-y".into(), pkg.into()]),
        PkgManager::Apk => ("apk", vec!["del".into(), pkg.into()]),
    }
}

/// Installed-package listing command per manager (parsers live in the
/// caller — apt/dpkg, dnf/yum repoquery, apk info differ).
pub fn list_installed_cmd() -> (&'static str, Vec<&'static str>) {
    match detect_pkg_manager() {
        PkgManager::Apt => (
            "dpkg-query",
            vec!["-W", "-f=${Package}\t${Version}\t${Architecture}\n"],
        ),
        PkgManager::Dnf | PkgManager::Yum => (
            "rpm",
            vec!["-qa", "--qf", "%{NAME}\\t%{VERSION}\\t%{ARCH}\\n"],
        ),
        PkgManager::Apk => ("apk", vec!["info", "-v"]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // Env-var overrides are process-global; serialize the env-touching
    // tests so parallel runs cannot race each other.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn env_guard() -> std::sync::MutexGuard<'static, ()> {
        ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[test]
    fn pkg_manager_detection_respects_override() {
        let _g = env_guard();
        // env override path is deterministic regardless of host tooling
        std::env::set_var("CARBON_PKG_MANAGER", "dnf");
        assert_eq!(detect_pkg_manager(), PkgManager::Dnf);
        std::env::set_var("CARBON_PKG_MANAGER", "apk");
        assert_eq!(detect_pkg_manager(), PkgManager::Apk);
        std::env::remove_var("CARBON_PKG_MANAGER");
    }

    #[test]
    fn firewall_detection_respects_override() {
        let _g = env_guard();
        std::env::set_var("CARBON_FIREWALL", "firewalld");
        assert_eq!(detect_firewall(), FirewallEngine::Firewalld);
        std::env::set_var("CARBON_FIREWALL", "none");
        assert_eq!(detect_firewall(), FirewallEngine::None);
        std::env::remove_var("CARBON_FIREWALL");
    }

    #[test]
    fn install_and_remove_cmds_are_wellformed() {
        let _g = env_guard();
        std::env::set_var("CARBON_PKG_MANAGER", "apt");
        let (prog, args) = install_cmd("hello");
        assert_eq!(prog, "apt-get");
        assert_eq!(args, vec!["install", "-y", "hello"]);
        let (prog, args) = remove_cmd("hello");
        assert_eq!(prog, "apt-get");
        assert_eq!(args, vec!["remove", "-y", "hello"]);
        std::env::set_var("CARBON_PKG_MANAGER", "apk");
        let (prog, args) = install_cmd("hello");
        assert_eq!(prog, "apk");
        assert_eq!(args, vec!["add", "hello"]);
        std::env::remove_var("CARBON_PKG_MANAGER");
    }

    #[test]
    fn parse_os_release_identifies_ubuntu_support() {
        let ubuntu = parse_os_release(
            "NAME=\"Ubuntu\"\nID=ubuntu\nVERSION_ID=\"24.04\"\nPRETTY_NAME=\"Ubuntu 24.04.1 LTS\"\n",
        );
        assert!(ubuntu.ubuntu_supported);
        assert_eq!(ubuntu.support_tier, "official");
        assert_eq!(ubuntu.version, "24.04");
        assert_eq!(ubuntu.pretty_name, "Ubuntu 24.04.1 LTS");

        let debian = parse_os_release("ID=debian\nVERSION_ID=\"12\"\n");
        assert!(!debian.ubuntu_supported);
        assert_eq!(debian.support_tier, "best-effort");

        let alpine =
            parse_os_release("ID=alpine\nVERSION_ID=3.20\nPRETTY_NAME=\"Alpine Linux v3.20\"\n");
        assert!(!alpine.ubuntu_supported);
        assert_eq!(alpine.support_tier, "unsupported");
    }

    #[test]
    fn refresh_and_upgradable_cmds_cover_all_managers() {
        let _g = env_guard();
        for m in ["apt", "dnf", "yum", "apk"] {
            std::env::set_var("CARBON_PKG_MANAGER", m);
            let (p1, a1) = refresh_index_cmd();
            assert!(!p1.is_empty() && !a1.is_empty(), "{m} refresh");
            let (p2, a2) = list_upgradable_cmd();
            assert!(!p2.is_empty() && !a2.is_empty(), "{m} upgradable");
            let (p3, _) = list_installed_cmd();
            assert!(!p3.is_empty(), "{m} installed");
        }
        std::env::remove_var("CARBON_PKG_MANAGER");
    }
}
