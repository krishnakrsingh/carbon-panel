use axum::{extract::Query, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Deserialize)]
pub struct PkgQuery {
    pub q: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Serialize)]
pub struct PackageEntry {
    pub name: String,
    pub version: String,
    pub arch: String,
}

#[derive(Deserialize)]
pub struct PowerBody {
    pub action: String,
}

pub async fn list_updates() -> impl IntoResponse {
    let (prog, args) = crate::platform::distro::list_upgradable_cmd();
    let out = tokio::task::spawn_blocking(move || Command::new(prog).args(&args).output()).await;

    let Ok(Ok(o)) = out else {
        return crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("package manager '{prog}' failed"),
        )
        .into_response();
    };
    let mut updates = Vec::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        if line.starts_with("Listing...") || line.trim().is_empty() {
            continue;
        }
        updates.push(line.to_string());
    }
    (
        StatusCode::OK,
        Json(serde_json::json!({ "count": updates.len(), "updates": updates })),
    )
        .into_response()
}

pub async fn list_installed(Query(q): Query<PkgQuery>) -> impl IntoResponse {
    let filter = q.q.unwrap_or_default().to_ascii_lowercase();
    let limit = q.limit.unwrap_or(120).min(400);
    let (prog, args) = crate::platform::distro::list_installed_cmd();

    let out = tokio::task::spawn_blocking(move || Command::new(prog).args(&args).output()).await;

    let Ok(Ok(o)) = out else {
        return crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("package listing via '{prog}' failed"),
        )
        .into_response();
    };

    let mut packages = Vec::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        let mut cols = line.split('\t');
        let name = cols.next().unwrap_or("").to_string();
        let version = cols.next().unwrap_or("").to_string();
        let arch = cols.next().unwrap_or("").to_string();
        if name.is_empty() {
            continue;
        }
        if !filter.is_empty() && !name.to_ascii_lowercase().contains(&filter) {
            continue;
        }
        packages.push(PackageEntry {
            name,
            version,
            arch,
        });
    }
    let total = packages.len();
    packages.truncate(limit);
    (
        StatusCode::OK,
        Json(serde_json::json!({ "total": total, "packages": packages })),
    )
        .into_response()
}

pub async fn refresh_updates() -> impl IntoResponse {
    let (prog, args) = crate::platform::distro::refresh_index_cmd();
    let out = tokio::task::spawn_blocking(move || Command::new(prog).args(&args).output()).await;
    match out {
        // dnf/yum `check-update` exits 100 when updates are available —
        // that is success for a refresh, not failure.
        Ok(Ok(o))
            if o.status.success()
                || ((prog == "dnf" || prog == "yum") && o.status.code() == Some(100)) =>
        {
            crate::features::observability::activity::record(
                "packages",
                &format!("refreshed {prog} index"),
                "ok",
            );
            (StatusCode::OK, Json(serde_json::json!({ "status": "ok", "output": String::from_utf8_lossy(&o.stdout).to_string() }))).into_response()
        }
        Ok(Ok(o)) => crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            String::from_utf8_lossy(&o.stderr).trim().to_string(),
        )
        .into_response(),
        _ => crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("{prog} index refresh failed"),
        )
        .into_response(),
    }
}

#[derive(Deserialize)]
pub struct PackageActionBody {
    pub name: String,
}

/// Debian package-name rules (subset, deliberately strict): 2–128 chars,
/// starts alphanumeric, then alnum / `+` / `-` / `.` / `:` / `~`.
pub fn is_valid_package_name(name: &str) -> bool {
    let n = name.trim();
    (2..=128).contains(&n.len())
        && n.chars()
            .next()
            .map(|c| c.is_ascii_alphanumeric())
            .unwrap_or(false)
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.' | ':' | '~'))
}

async fn pkg_action(verb: &str, name: &str) -> impl IntoResponse {
    if !is_valid_package_name(name) {
        return crate::core::error::CarbonError::bad_request("invalid package name")
            .into_response();
    }
    let pkg = name.trim().to_string();
    // install/remove per detected manager (ARC-02). `--no-install-recommends`
    // is apt-only; dnf/yum/apk don't need an equivalent flag for our use.
    let (prog, mut args) = if verb == "install" {
        crate::platform::distro::install_cmd(&pkg)
    } else {
        crate::platform::distro::remove_cmd(&pkg)
    };
    if prog == "apt-get" {
        // keep recommendation-slim installs on Debian/Ubuntu
        let pos = args.iter().position(|a| a == "-y").unwrap_or(0);
        args.insert(pos + 1, "--no-install-recommends".to_string());
    }
    let label = format!("{verb} {pkg} ({prog})");
    let out = tokio::task::spawn_blocking(move || Command::new(prog).args(&args).output()).await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            crate::features::observability::activity::record("packages", &label, "ok");
            (StatusCode::OK, Json(serde_json::json!({ "status": "ok", "output": String::from_utf8_lossy(&o.stdout).to_string() }))).into_response()
        }
        Ok(Ok(o)) => crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            String::from_utf8_lossy(&o.stderr).trim().to_string(),
        )
        .into_response(),
        _ => crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("{prog} failed to run"),
        )
        .into_response(),
    }
}

pub async fn install_package(Json(body): Json<PackageActionBody>) -> impl IntoResponse {
    pkg_action("install", &body.name).await
}

pub async fn remove_package(Json(body): Json<PackageActionBody>) -> impl IntoResponse {
    pkg_action("remove", &body.name).await
}

// ---------- Host settings (SYS-07) ----------

/// Extract the timezone from `timedatectl show -p Timezone --value` output.
pub fn parse_timezone_output(out: &str) -> Option<String> {
    let tz = out.trim();
    if tz.is_empty() || tz.contains(char::is_whitespace) {
        None
    } else {
        Some(tz.to_string())
    }
}

pub fn is_valid_hostname(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && n.len() <= 253
        && !n.starts_with('-')
        && !n.ends_with('-')
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.'))
        && n.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
        })
}

pub fn is_valid_timezone(tz: &str) -> bool {
    let t = tz.trim();
    !t.is_empty()
        && t.len() <= 64
        && !t.contains("..")
        && !t.starts_with('/')
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+' | '/'))
}

pub async fn get_host() -> impl IntoResponse {
    let out = tokio::task::spawn_blocking(|| {
        let hostname = Command::new("hostname")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default();
        let timezone = Command::new("timedatectl")
            .args(["show", "-p", "Timezone", "--value"])
            .output()
            .ok()
            .and_then(|o| parse_timezone_output(&String::from_utf8_lossy(&o.stdout)))
            .unwrap_or_default();
        (hostname, timezone)
    })
    .await;
    match out {
        Ok((hostname, timezone)) => (
            StatusCode::OK,
            Json(serde_json::json!({ "hostname": hostname, "timezone": timezone })),
        )
            .into_response(),
        Err(_) => crate::core::error::CarbonError::internal("host query failed").into_response(),
    }
}

#[derive(Deserialize)]
pub struct HostnameBody {
    pub hostname: String,
}

pub async fn set_hostname(Json(body): Json<HostnameBody>) -> impl IntoResponse {
    if !is_valid_hostname(&body.hostname) {
        return crate::core::error::CarbonError::bad_request("invalid hostname").into_response();
    }
    let name = body.hostname.trim().to_string();
    let name_for_cmd = name.clone();
    let out = tokio::task::spawn_blocking(move || {
        Command::new("hostnamectl")
            .args(["set-hostname", &name_for_cmd])
            .output()
    })
    .await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            crate::features::observability::activity::record(
                "system",
                &format!("hostname set to {name}"),
                "ok",
            );
            (StatusCode::OK, Json(serde_json::json!({ "status": "ok" }))).into_response()
        }
        Ok(Ok(o)) => crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            String::from_utf8_lossy(&o.stderr).trim().to_string(),
        )
        .into_response(),
        _ => crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "hostnamectl failed to run",
        )
        .into_response(),
    }
}

#[derive(Deserialize)]
pub struct TimezoneBody {
    pub timezone: String,
}

pub async fn set_timezone(Json(body): Json<TimezoneBody>) -> impl IntoResponse {
    if !is_valid_timezone(&body.timezone) {
        return crate::core::error::CarbonError::bad_request("invalid timezone").into_response();
    }
    let tz = body.timezone.trim().to_string();
    let tz_for_cmd = tz.clone();
    let out = tokio::task::spawn_blocking(move || {
        Command::new("timedatectl")
            .args(["set-timezone", &tz_for_cmd])
            .output()
    })
    .await;
    match out {
        Ok(Ok(o)) if o.status.success() => {
            crate::features::observability::activity::record(
                "system",
                &format!("timezone set to {tz}"),
                "ok",
            );
            (StatusCode::OK, Json(serde_json::json!({ "status": "ok" }))).into_response()
        }
        Ok(Ok(o)) => crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            String::from_utf8_lossy(&o.stderr).trim().to_string(),
        )
        .into_response(),
        _ => crate::core::error::CarbonError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "timedatectl failed to run",
        )
        .into_response(),
    }
}

pub async fn system_power(Json(body): Json<PowerBody>) -> impl IntoResponse {
    let action = body.action.as_str();
    if action != "reboot" && action != "poweroff" {
        return crate::core::error::CarbonError::bad_request("unsupported power action")
            .into_response();
    }
    crate::features::observability::activity::record(
        "system",
        &format!("triggered {action}"),
        "ok",
    );
    let act = action.to_string();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        let _ = Command::new("systemctl").arg(&act).spawn();
    });
    (
        StatusCode::OK,
        Json(serde_json::json!({ "status": "scheduled", "action": action })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_name_rules() {
        assert!(is_valid_package_name("htop"));
        assert!(is_valid_package_name("python3.11"));
        assert!(is_valid_package_name("g++"));
        assert!(is_valid_package_name("libfoo-dev"));
        assert!(!is_valid_package_name("a"));
        assert!(!is_valid_package_name("-rf"));
        assert!(!is_valid_package_name("htop;rm -rf /"));
        assert!(!is_valid_package_name("htop $(whoami)"));
        assert!(!is_valid_package_name(""));
        assert!(!is_valid_package_name("has space"));
    }

    #[test]
    fn hostname_rules() {
        assert!(is_valid_hostname("uno-q"));
        assert!(is_valid_hostname("panel.home"));
        assert!(!is_valid_hostname("-bad"));
        assert!(!is_valid_hostname("bad..name"));
        assert!(!is_valid_hostname("bad name"));
        assert!(!is_valid_hostname(""));
    }

    #[test]
    fn timezone_rules() {
        assert!(is_valid_timezone("Europe/London"));
        assert!(is_valid_timezone("UTC"));
        assert!(is_valid_timezone("America/New_York"));
        assert!(!is_valid_timezone("../../etc/passwd"));
        assert!(!is_valid_timezone("/etc/localtime"));
        assert!(!is_valid_timezone("Has Space"));
    }

    #[test]
    fn timezone_output_parsing() {
        assert_eq!(
            parse_timezone_output("Asia/Kolkata\n").as_deref(),
            Some("Asia/Kolkata")
        );
        assert_eq!(parse_timezone_output(""), None);
        assert_eq!(parse_timezone_output("two words"), None);
    }
}
