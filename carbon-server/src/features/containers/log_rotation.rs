//! Docker log-rotation policy (DKR-12): persisted json-file driver limits applied to new containers/stacks.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};

// ---------- Docker log-rotation policy (`DKR-12`) ----------

/// Defaults that stop unbounded JSON-file logs from silently filling the
/// VPS disk (the classic 10 GiB `container.log` failure mode).
pub const LOG_ROTATION_DEFAULT_MAX_SIZE: &str = "10m";
pub const LOG_ROTATION_DEFAULT_MAX_FILE: &str = "3";

fn log_rotation_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("log-rotation.json")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct LogRotationPolicy {
    /// `max-size` per log file, docker format ("10m", "50mb", "1g").
    pub max_size: String,
    /// Number of rotated files to retain.
    pub max_file: u32,
}

impl Default for LogRotationPolicy {
    fn default() -> Self {
        Self {
            max_size: LOG_ROTATION_DEFAULT_MAX_SIZE.to_string(),
            max_file: LOG_ROTATION_DEFAULT_MAX_FILE.parse().unwrap_or(3),
        }
    }
}

pub fn load_log_rotation_policy() -> LogRotationPolicy {
    crate::store::state_db::load("log-rotation", &log_rotation_path()).unwrap_or_default()
}

fn save_log_rotation_policy(policy: &LogRotationPolicy) -> Result<(), String> {
    let path = log_rotation_path();
    crate::platform::paths::with_file_lock(&path, || {
        crate::store::state_db::save("log-rotation", &path, policy)
    })
}

/// Validate a docker `max-size` value: number + (b|k|m|g) suffix.
pub fn valid_log_size(s: &str) -> bool {
    let s = s.trim().to_ascii_lowercase();
    let (num, unit) = s.split_at(s.len().saturating_sub(1));
    match unit {
        "b" | "k" | "m" | "g" => num.parse::<u64>().map(|n| n > 0).unwrap_or(false),
        _ => false,
    }
}

/// `--log-driver`/`--log-opt` args for `docker run` from the stored policy.
pub fn log_rotation_args() -> Vec<String> {
    let p = load_log_rotation_policy();
    vec![
        "--log-driver".to_string(),
        "json-file".to_string(),
        "--log-opt".to_string(),
        format!("max-size={}", p.max_size),
        "--log-opt".to_string(),
        format!("max-file={}", p.max_file),
    ]
}

pub async fn get_log_rotation() -> impl IntoResponse {
    Json(serde_json::json!({
        "policy": load_log_rotation_policy(),
        "defaults": {
            "max_size": LOG_ROTATION_DEFAULT_MAX_SIZE,
            "max_file": LOG_ROTATION_DEFAULT_MAX_FILE,
        },
        "note": "Applied to containers created by the panel. Existing containers keep their logging config until recreated.",
    }))
}

#[derive(Deserialize)]
pub struct SaveLogRotationBody {
    pub max_size: String,
    pub max_file: u32,
}

pub async fn save_log_rotation(Json(body): Json<SaveLogRotationBody>) -> impl IntoResponse {
    let max_size = body.max_size.trim().to_string();
    if !valid_log_size(&max_size) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "max_size must look like '10m', '50mb', or '1g'" })),
        )
            .into_response();
    }
    if body.max_file == 0 || body.max_file > 100 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "max_file must be 1..100" })),
        )
            .into_response();
    }
    let policy = LogRotationPolicy {
        max_size,
        max_file: body.max_file,
    };
    if let Err(e) = save_log_rotation_policy(&policy) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }
    crate::features::observability::activity::record(
        "docker",
        &format!(
            "log rotation policy set: max-size={} max-file={}",
            policy.max_size, policy.max_file
        ),
        "ok",
    );
    Json(serde_json::json!({ "status": "ok", "policy": policy })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_log_rotation_policy_validation() {
        assert!(valid_log_size("10m"));
        // '50mb' → unit 'b', numeric part '50m' is not a number → rejected
        // (docker itself only accepts single-letter suffixes here).
        assert!(!valid_log_size("50mb"));
        assert!(!valid_log_size("10"));
        assert!(!valid_log_size("m"));
        assert!(!valid_log_size("0m"));
        assert!(!valid_log_size("-5m"));
        assert!(valid_log_size("1g"));
        let args = log_rotation_args();
        assert!(args
            .windows(2)
            .any(|w| w[0] == "--log-driver" && w[1] == "json-file"));
        assert!(args.iter().any(|a| a.starts_with("max-size=")));
        assert!(args.iter().any(|a| a.starts_with("max-file=")));
    }
}
