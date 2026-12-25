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
    let started = std::time::Instant::now();
    let out = Command::new("sh").args(["-c", &job.command]).output();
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
        kind: body.kind.unwrap_or_else(default_kind),
        schedule_label: body.schedule_label.unwrap_or_default(),
        history: Vec::new(),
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

pub async fn update_cron(
    AxumPath(id): AxumPath<String>,
    Json(body): Json<UpdateCronRequest>,
) -> impl IntoResponse {
    let mut jobs = load_jobs();
    let Some(pos) = jobs.iter().position(|j| j.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "cron job not found" })),
        )
            .into_response();
    };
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
        job.interval_mins = mins.max(1);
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
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

pub async fn toggle_cron(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    let mut jobs = load_jobs();
    let Some(pos) = jobs.iter().position(|j| j.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "cron job not found" })),
        )
            .into_response();
    };
    jobs[pos].enabled = !jobs[pos].enabled;
    let updated = jobs[pos].clone();
    match save_jobs(&jobs) {
        Ok(_) => (StatusCode::OK, Json(serde_json::json!(updated))).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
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
