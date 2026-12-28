//! Distro & firewall engine abstraction (`ARC-02` phase 1).
//!
//! Detects the host's package manager and firewall engine once (env
//! overrides `CARBON_PKG_MANAGER` / `CARBON_FIREWALL` win for testing), and
//! exposes command builders so package operations work on Debian/Ubuntu
//! (`apt`/`dpkg`), RHEL-family (`dnf`/`yum`/`microdnf`), and Alpine (`apk`).
//! Firewall rule *editing* stays iptables-shaped; on hosts without iptables
//! the panel now says so explicitly instead of failing with confusing
//! command-not-found errors.

use serde::Serialize;
use std::process::Command;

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
