use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};

/// Path to the persisted cron jobs (`<config-dir>/crons.json`).
fn cron_path() -> std::path::PathBuf {
    crate::platform::paths::config_file("crons.json")
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CronRun {
    pub epoch: u64,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub output: String,
}

fn default_kind() -> String {
    "shell".to_string()
}

#[derive(Clone, Serialize, Deserialize)]
pub struct CronJob {
    pub id: String,
    pub name: String,
    pub command: String,
    pub interval_mins: u64,
    pub enabled: bool,
    pub last_run_epoch: Option<u64>,
    pub last_exit_code: Option<i32>,
    pub last_output: Option<String>,
    #[serde(default = "default_kind")]
    pub kind: String,
    #[serde(default)]
    pub schedule_label: String,
    #[serde(default)]
    pub history: Vec<CronRun>,
}

#[derive(Deserialize)]
pub struct CreateCronRequest {
    pub name: String,
    pub command: String,
    pub interval_mins: u64,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub schedule_label: Option<String>,
}

#[derive(Deserialize)]
pub struct UpdateCronRequest {
    pub name: Option<String>,
    pub command: Option<String>,
    pub interval_mins: Option<u64>,
    pub enabled: Option<bool>,
    pub kind: Option<String>,
    pub schedule_label: Option<String>,
}

use crate::core::time::now_secs;

pub fn load_jobs() -> Vec<CronJob> {
    crate::store::state_db::load("crons", &cron_path()).unwrap_or_default()
}

fn save_jobs(jobs: &[CronJob]) -> Result<(), String> {
    crate::store::state_db::save("crons", &cron_path(), &jobs.to_vec())
}

/// Maximum wall-clock time for one cron execution; the child is killed
/// (process-group via `kill_on_drop`) past this bound instead of blocking a
/// Tokio worker thread indefinitely.
const CRON_TIMEOUT_SECS: u64 = 600;

async fn exec_job(job: &mut CronJob) {
    let started = std::time::Instant::now();
    let out = if let Some(reason) = crate::features::mcp::exec::blocked_reason(&job.command) {
        Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!("cron command refused by safety deny-list: {reason}"),
        ))
    } else {
        let mut cmd = tokio::process::Command::new("sh");
        cmd.args(["-c", &job.command]).kill_on_drop(true);
        match tokio::time::timeout(
            std::time::Duration::from_secs(CRON_TIMEOUT_SECS),
            cmd.output(),
        )
        .await
        {
            Ok(o) => Ok(o),
            Err(_) => Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("cron command exceeded {CRON_TIMEOUT_SECS}s timeout"),
            )),
        }
    };
    let out: std::io::Result<std::process::Output> = match out {
        Ok(o) => o,
        Err(_) => Err(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("cron command exceeded {CRON_TIMEOUT_SECS}s timeout"),
        )),
    };
    let epoch = now_secs();
    let duration_ms = started.elapsed().as_millis() as u64;
    job.last_run_epoch = Some(epoch);
    let (exit_code, text) = match out {
        Ok(o) => {
            let mut text = String::from_utf8_lossy(&o.stdout).to_string();
            let err = String::from_utf8_lossy(&o.stderr);
            if !err.is_empty() {
                if !text.is_empty() {
                    text.push('\n');
                }
                text.push_str(&err);
            }
            if text.len() > 8192 {
                text.truncate(8192);
            }
            (o.status.code(), text)
        }
        Err(e) => (Some(-1), e.to_string()),
    };
    job.last_exit_code = exit_code;
    job.last_output = Some(text.clone());
    job.history.insert(
        0,
        CronRun {
            epoch,
            exit_code,
            duration_ms,
            output: text,
        },
    );
    job.history.truncate(20);
}

pub fn spawn_scheduler() {
    tokio::spawn(async {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(30));
        loop {
            tick.tick().await;
            let mut jobs = load_jobs();
            let now = now_secs();
            let mut changed = false;
            for job in &mut jobs {
                if !job.enabled || job.interval_mins == 0 {
                    continue;
                }
                let due = match job.last_run_epoch {
                    None => true,
                    Some(last) => now.saturating_sub(last) >= job.interval_mins * 60,
                };
                if due {
                    exec_job(job).await;
                    changed = true;
                }
            }
            if changed {
                let _ = save_jobs(&jobs);
            }
        }
    });
}

pub async fn list_crons() -> Json<Vec<CronJob>> {
    Json(load_jobs())
}

/// Hardening bounds for cron inputs: names/labels stay identifier-sized
/// and commands stay well under shell ARG_MAX territory.
const CRON_MAX_NAME_LEN: usize = 128;
const CRON_MAX_COMMAND_LEN: usize = 16_384;
const CRON_MAX_INTERVAL_MINS: u64 = 525_600; // one year

fn cron_input_error(name: &str, command: &str) -> Option<String> {
    if name.trim().is_empty() || command.trim().is_empty() {
        return Some("name and command are required".to_string());
    }
    if name.chars().count() > CRON_MAX_NAME_LEN {
        return Some(format!("name exceeds {CRON_MAX_NAME_LEN} characters"));
    }
    if command.len() > CRON_MAX_COMMAND_LEN {
        return Some(format!("command exceeds {CRON_MAX_COMMAND_LEN} bytes"));
    }
    if let Some(reason) = crate::features::mcp::exec::blocked_reason(command) {
        return Some(format!(
            "command refused by safety deny-list: {reason} (scheduled jobs run as the panel user)"
        ));
    }
    None
}

pub async fn create_cron(Json(body): Json<CreateCronRequest>) -> impl IntoResponse {
    if let Some(e) = cron_input_error(&body.name, &body.command) {
        return crate::core::error::CarbonError::bad_request(e).into_response();
    }
    let mut jobs = load_jobs();
    if jobs.len() >= 500 {
        return crate::core::error::CarbonError::bad_request("cron job limit reached (500)")
            .into_response();
    }
    let job = CronJob {
        id: crate::features::identity::auth::random_hex(6),
        name: body.name.trim().to_string(),
        command: body.command,
        interval_mins: body.interval_mins.clamp(1, CRON_MAX_INTERVAL_MINS),
        enabled: true,
        last_run_epoch: None,
        last_exit_code: None,
        last_output: None,
        kind: body.kind.unwrap_or_else(default_kind),
        schedule_label: body.schedule_label.unwrap_or_default(),
        history: Vec::new(),
    };
    jobs.push(job.clone());
    match save_jobs(&jobs) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!(job))).into_response(),
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

pub async fn run_cron_now(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut jobs = load_jobs();
    let Some(pos) = jobs.iter().position(|j| j.id == id) else {
        return crate::core::error::CarbonError::not_found("cron job not found").into_response();
    };
    exec_job(&mut jobs[pos]).await;
    let updated = jobs[pos].clone();
    let _ = save_jobs(&jobs);
    (StatusCode::OK, Json(serde_json::json!(updated))).into_response()
}

pub async fn update_cron(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateCronRequest>,
) -> impl IntoResponse {
    let mut jobs = load_jobs();
    let Some(pos) = jobs.iter().position(|j| j.id == id) else {
        return crate::core::error::CarbonError::not_found("cron job not found").into_response();
    };
    if let Some(name) = body.name.as_deref() {
        if name.chars().count() > CRON_MAX_NAME_LEN {
            return crate::core::error::CarbonError::new(
                StatusCode::BAD_REQUEST,
                format!("name exceeds {CRON_MAX_NAME_LEN} characters"),
            )
            .into_response();
        }
    }
    if let Some(cmd) = body.command.as_deref().filter(|s| !s.trim().is_empty()) {
        if let Some(e) = cron_input_error("update", cmd) {
            return crate::core::error::CarbonError::new(StatusCode::BAD_REQUEST, e)
                .into_response();
        }
    }
    let job = &mut jobs[pos];
    if let Some(name) = body
        .name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
    {
        job.name = name;
    }
    if let Some(cmd) = body.command.filter(|s| !s.trim().is_empty()) {
        job.command = cmd;
    }
    if let Some(mins) = body.interval_mins {
        job.interval_mins = mins.clamp(1, CRON_MAX_INTERVAL_MINS);
    }
    if let Some(enabled) = body.enabled {
        job.enabled = enabled;
    }
    if let Some(kind) = body.kind {
        job.kind = kind;
    }
    if let Some(label) = body.schedule_label {
        job.schedule_label = label;
    }
    let updated = job.clone();
    match save_jobs(&jobs) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!(updated))).into_response(),
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

pub async fn toggle_cron(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut jobs = load_jobs();
    let Some(pos) = jobs.iter().position(|j| j.id == id) else {
        return crate::core::error::CarbonError::not_found("cron job not found").into_response();
    };
    jobs[pos].enabled = !jobs[pos].enabled;
    let updated = jobs[pos].clone();
    match save_jobs(&jobs) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!(updated))).into_response(),
        Err(e) => crate::core::error::CarbonError::internal(e).into_response(),
    }
}

pub async fn delete_cron(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut jobs = load_jobs();
    let before = jobs.len();
    jobs.retain(|j| j.id != id);
    if jobs.len() == before {
        return crate::core::error::CarbonError::not_found("cron job not found").into_response();
    }
    let _ = save_jobs(&jobs);
    (
        StatusCode::OK,
        Json(serde_json::json!({ "status": "deleted" })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cron_input_bounds_enforced() {
        assert!(cron_input_error("job", "echo hi").is_none());
        assert!(cron_input_error("", "echo hi").is_some());
        assert!(cron_input_error("job", "  ").is_some());
        assert!(cron_input_error(&"x".repeat(CRON_MAX_NAME_LEN + 1), "echo hi").is_some());
        assert!(cron_input_error("job", &"x".repeat(CRON_MAX_COMMAND_LEN + 1)).is_some());
        assert!(cron_input_error(&"x".repeat(CRON_MAX_NAME_LEN), "echo hi").is_none());
        // Catastrophic commands may not be scheduled either.
        assert!(cron_input_error("job", "rm -rf /").is_some());
    }
}
