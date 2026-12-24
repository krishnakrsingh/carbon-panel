use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};

/// Path to the persisted cron jobs (`<config-dir>/crons.json`).
fn cron_path() -> std::path::PathBuf {
    crate::paths::config_file("crons.json")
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
}

#[derive(Deserialize)]
pub struct CreateCronRequest {
    pub name: String,
    pub command: String,
    pub interval_mins: u64,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn load_jobs() -> Vec<CronJob> {
    let path = cron_path();
    if !path.exists() {
        return Vec::new();
    }
    fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_jobs(jobs: &[CronJob]) -> Result<(), String> {
    let path = cron_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(jobs).map_err(|e| e.to_string())?;
    crate::paths::atomic_write(&path, json).map_err(|e| e.to_string())
}

fn exec_job(job: &mut CronJob) {
    let out = Command::new("sh").args(["-c", &job.command]).output();
    job.last_run_epoch = Some(now_secs());
    match out {
        Ok(o) => {
            job.last_exit_code = o.status.code();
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
            job.last_output = Some(text);
        }
        Err(e) => {
            job.last_exit_code = Some(-1);
            job.last_output = Some(e.to_string());
        }
    }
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
                    exec_job(job);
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

pub async fn create_cron(Json(body): Json<CreateCronRequest>) -> impl IntoResponse {
    if body.name.trim().is_empty() || body.command.trim().is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "name and command are required" })),
        )
            .into_response();
    }
    let mut jobs = load_jobs();
    let job = CronJob {
        id: crate::auth::random_hex(6),
        name: body.name.trim().to_string(),
        command: body.command,
        interval_mins: body.interval_mins.max(1),
        enabled: true,
        last_run_epoch: None,
        last_exit_code: None,
        last_output: None,
    };
    jobs.push(job.clone());
    match save_jobs(&jobs) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!(job))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn run_cron_now(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut jobs = load_jobs();
    let Some(pos) = jobs.iter().position(|j| j.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "cron job not found" })),
        )
            .into_response();
    };
    exec_job(&mut jobs[pos]);
    let updated = jobs[pos].clone();
    let _ = save_jobs(&jobs);
    (StatusCode::OK, Json(serde_json::json!(updated))).into_response()
}

pub async fn delete_cron(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut jobs = load_jobs();
    let before = jobs.len();
    jobs.retain(|j| j.id != id);
    if jobs.len() == before {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "cron job not found" })),
        )
            .into_response();
    }
    let _ = save_jobs(&jobs);
    (
        StatusCode::OK,
        Json(serde_json::json!({ "status": "deleted" })),
    )
        .into_response()
}
