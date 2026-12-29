//! Version check & self-update (`UPD-01`, `UPD-02`) — reports the running panel
//! version, checks GitHub Releases for a newer tag (gracefully degrades offline),
//! and provides a SHA-256-verified atomic binary swap with `.bak` rollback.

use axum::{http::StatusCode, response::IntoResponse, Json};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf, process::Command};

const REPO: &str = "krishnakrsingh/carbon-panel";

pub fn is_newer(current: &str, latest: &str) -> bool {
    let parse = |v: &str| -> Vec<u64> {
        v.trim()
            .trim_start_matches(['v', 'V'])
            .split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let a = parse(current);
    let b = parse(latest);
    for i in 0..a.len().max(b.len()) {
        let av = *a.get(i).unwrap_or(&0);
        let bv = *b.get(i).unwrap_or(&0);
        if bv > av {
            return true;
        }
        if bv < av {
            return false;
        }
    }
    false
}

/// Picks the release binary asset matching `arch` (`x86_64` / `aarch64`, also
/// accepting `amd64` / `arm64` as used by the CI-published assets) and its
/// checksum manifest URL (per-asset `<name>.sha256` or combined `SHA256SUMS`).
pub fn select_release_asset<'a>(
    assets: &'a [serde_json::Value],
    arch: &str,
) -> Option<(&'a str, &'a str, Option<&'a str>)> {
    let arch_needles: &[&str] = match arch {
        "x86_64" | "amd64" => &["x86_64", "amd64"],
        "aarch64" | "arm64" => &["aarch64", "arm64"],
        other => &[other],
    };
    let mut bin: Option<(&'a str, &'a str)> = None;
    let mut combined_sums: Option<&'a str> = None;
    let mut per_asset_sums: Vec<(&'a str, &'a str)> = Vec::new();

    for a in assets {
        let (Some(name), Some(url)) = (a["name"].as_str(), a["browser_download_url"].as_str())
        else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".sha256") {
            per_asset_sums.push((name, url));
            continue;
        }
        if lower.contains("sha256") || lower == "checksums.txt" {
            combined_sums = Some(url);
            continue;
        }
        if bin.is_none()
            && arch_needles.iter().any(|n| lower.contains(n))
            && !lower.ends_with(".sig")
            && !lower.ends_with(".minisig")
            && (lower.contains("linux") || lower.contains("carbon"))
        {
            bin = Some((name, url));
        }
    }
    let (name, url) = bin?;
    let expected_sums = format!("{name}.sha256");
    let sums = per_asset_sums
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(&expected_sums))
        .map(|(_, u)| *u)
        .or(combined_sums);
    Some((name, url, sums))
}

/// Parses a `sha256sum` formatted manifest for the given asset filename.
pub fn parse_sha256_for_asset(sums_text: &str, asset_name: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        let base = name.rsplit('/').next().unwrap_or(name);
        if (name == asset_name || base == asset_name)
            && hash.len() == 64
            && hash.chars().all(|c| c.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn fetch_latest_release() -> Option<serde_json::Value> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "8",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: carbon-panel",
            &url,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    serde_json::from_slice(&out.stdout).ok()
}

pub async fn get_version() -> impl IntoResponse {
    let current = env!("CARGO_PKG_VERSION");
    let mut latest: Option<String> = None;
    let mut release_url: Option<String> = None;
    let mut notes: Option<String> = None;

    if let Some(json) = tokio::task::spawn_blocking(fetch_latest_release)
        .await
        .ok()
        .flatten()
    {
        latest = json["tag_name"].as_str().map(|s| s.to_string());
        release_url = json["html_url"].as_str().map(|s| s.to_string());
        notes = json["body"].as_str().map(|s| {
            if s.len() > 2000 {
                s[..2000].to_string()
            } else {
                s.to_string()
            }
        });
    }

    let update_available = latest
        .as_deref()
        .map(|l| is_newer(current, l))
        .unwrap_or(false);

    Json(serde_json::json!({
        "current": current,
        "latest": latest,
        "update_available": update_available,
        "release_url": release_url.unwrap_or_else(|| format!("https://github.com/{REPO}/releases")),
        "notes": notes,
    }))
}

pub async fn perform_update() -> impl IntoResponse {
    if !cfg!(target_os = "linux") {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({
                "ok": false,
                "error": "In-place binary self-update is only supported on Linux hosts."
            })),
        );
    }

    let result = tokio::task::spawn_blocking(|| -> Result<serde_json::Value, String> {
        let release = fetch_latest_release()
            .ok_or_else(|| "Could not fetch latest release metadata from GitHub.".to_string())?;
        let tag = release["tag_name"]
            .as_str()
            .ok_or_else(|| "Release is missing tag_name.".to_string())?;
        let current = env!("CARGO_PKG_VERSION");
        if !is_newer(current, tag) {
            return Ok(serde_json::json!({
                "ok": true,
                "updated": false,
                "version": current,
                "message": format!("Already running the latest version ({current}).")
            }));
        }

        let assets = release["assets"]
            .as_array()
            .ok_or_else(|| "Release has no downloadable assets.".to_string())?;
        let (asset_name, asset_url, sums_url) =
            select_release_asset(assets, std::env::consts::ARCH).ok_or_else(|| {
                format!(
                    "No matching Linux binary asset found for architecture {}.",
                    std::env::consts::ARCH
                )
            })?;
        let sums_url = sums_url
            .ok_or_else(|| "Release is missing a SHA256SUMS manifest; refusing unverified update.".to_string())?;

        // Fetch and parse checksum manifest
        let sums_out = Command::new("curl")
            .args(["-fsSL", "--max-time", "15", sums_url])
            .output()
            .map_err(|e| format!("Failed to download checksums: {e}"))?;
        if !sums_out.status.success() {
            return Err("Failed to download SHA256SUMS manifest.".to_string());
        }
        let sums_text = String::from_utf8_lossy(&sums_out.stdout);
        let expected_sha = parse_sha256_for_asset(&sums_text, asset_name)
            .ok_or_else(|| format!("No SHA-256 entry found for {asset_name}."))?;

        let tmp_dir = PathBuf::from(format!(
            "/tmp/carbon-update-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&tmp_dir);
        fs::create_dir_all(&tmp_dir).map_err(|e| format!("Failed to create temp dir: {e}"))?;
        let staged = tmp_dir.join("carbon.new");

        let dl = Command::new("curl")
            .args([
                "-fsSL",
                "--max-time",
                "120",
                "-o",
                &staged.to_string_lossy(),
                asset_url,
            ])
            .output()
            .map_err(|e| format!("Failed to download release binary: {e}"))?;
        if !dl.status.success() {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err("Release binary download failed.".to_string());
        }

        // Verify SHA-256 digest before touching the live binary
        let bytes = fs::read(&staged).map_err(|e| format!("Failed to read staged binary: {e}"))?;
        let actual_sha = hex::encode(Sha256::digest(&bytes));
        if actual_sha != expected_sha {
            let _ = fs::remove_dir_all(&tmp_dir);
            return Err(format!(
                "SHA-256 mismatch for {asset_name} (expected {expected_sha}, got {actual_sha})."
            ));
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&staged, fs::Permissions::from_mode(0o755));
        }

        let current_exe =
            std::env::current_exe().map_err(|e| format!("Cannot locate running binary: {e}"))?;
        let backup = current_exe.with_extension("bak");
        let _ = fs::copy(&current_exe, &backup);

        // Atomic swap via rename (fallback to copy+rename if /tmp is cross-device)
        if fs::rename(&staged, &current_exe).is_err() {
            let neighbor = current_exe.with_extension("new");
            fs::copy(&staged, &neighbor)
                .map_err(|e| format!("Failed to stage binary next to target: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&neighbor, fs::Permissions::from_mode(0o755));
            }
            fs::rename(&neighbor, &current_exe).map_err(|e| {
                let _ = fs::remove_file(&neighbor);
                format!("Failed to swap binary atomically: {e}")
            })?;
        }
        let _ = fs::remove_dir_all(&tmp_dir);

        // Trigger systemd graceful restart in background if available
        let _ = Command::new("sh")
            .args(["-c", "(sleep 1 && systemctl restart carbon) >/dev/null 2>&1 &"])
            .spawn();

        Ok(serde_json::json!({
            "ok": true,
            "updated": true,
            "previous": current,
            "version": tag,
            "sha256": actual_sha,
            "backup": backup.to_string_lossy(),
            "message": format!("Updated to {tag}. Verified SHA-256 and backed up previous binary to {}. Restarting service…", backup.display())
        }))
    })
    .await;

    match result {
        Ok(Ok(payload)) => (StatusCode::OK, Json(payload)),
        Ok(Err(err)) => (
            StatusCode::BAD_GATEWAY,
            Json(serde_json::json!({ "ok": false, "error": err })),
        ),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "error": e.to_string() })),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags() {
        assert!(is_newer("2.0.0", "v2.0.1"));
        assert!(is_newer("2.0.0", "v2.1.0"));
        assert!(is_newer("2.0.0", "3.0.0"));
        assert!(!is_newer("2.0.0", "v2.0.0"));
        assert!(!is_newer("2.1.0", "v2.0.9"));
    }

    #[test]
    fn selects_matching_linux_asset_and_checksums() {
        let assets = vec![
            serde_json::json!({
                "name": "carbon-linux-aarch64",
                "browser_download_url": "https://example.com/arm64"
            }),
            serde_json::json!({
                "name": "carbon-linux-x86_64",
                "browser_download_url": "https://example.com/amd64"
            }),
            serde_json::json!({
                "name": "SHA256SUMS",
                "browser_download_url": "https://example.com/SHA256SUMS"
            }),
        ];
        let (name, url, sums) = select_release_asset(&assets, "x86_64").unwrap();
        assert_eq!(name, "carbon-linux-x86_64");
        assert_eq!(url, "https://example.com/amd64");
        assert_eq!(sums, Some("https://example.com/SHA256SUMS"));
    }

    #[test]
    fn selects_ci_named_assets_and_matching_checksum() {
        let assets = vec![
            serde_json::json!({
                "name": "carbon-linux-arm64",
                "browser_download_url": "https://example.com/arm64"
            }),
            serde_json::json!({
                "name": "carbon-linux-arm64.sha256",
                "browser_download_url": "https://example.com/arm64.sha256"
            }),
            serde_json::json!({
                "name": "carbon-linux-amd64",
                "browser_download_url": "https://example.com/amd64"
            }),
            serde_json::json!({
                "name": "carbon-linux-amd64.sha256",
                "browser_download_url": "https://example.com/amd64.sha256"
            }),
            serde_json::json!({
                "name": "carbon-linux-amd64.minisig",
                "browser_download_url": "https://example.com/amd64.minisig"
            }),
        ];
        let (name, url, sums) = select_release_asset(&assets, "x86_64").unwrap();
        assert_eq!(name, "carbon-linux-amd64");
        assert_eq!(url, "https://example.com/amd64");
        assert_eq!(sums, Some("https://example.com/amd64.sha256"));

        let (name, _, sums) = select_release_asset(&assets, "aarch64").unwrap();
        assert_eq!(name, "carbon-linux-arm64");
        assert_eq!(sums, Some("https://example.com/arm64.sha256"));
    }

    #[test]
    fn parses_sha256_manifest_lines() {
        let hash = "a".repeat(64);
        let sums = format!("{hash}  carbon-linux-x86_64\n");
        assert_eq!(
            parse_sha256_for_asset(&sums, "carbon-linux-x86_64"),
            Some(hash)
        );
        assert!(parse_sha256_for_asset(&sums, "other").is_none());
    }
}
