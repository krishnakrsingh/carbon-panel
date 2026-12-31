//! Async background jobs for MCP (`start_job` / `list_jobs` / `tail_job_logs`
//! / `kill_job`) so builds, upgrades, and restores never hit 60s client timeouts.

use rand_core::RngCore;
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
};
use tokio::{io::AsyncReadExt, process::Command};

use crate::core::time::now_secs;

const MAX_JOBS: usize = 20;
const MAX_LOG_BYTES: usize = 256 * 1024;

#[derive(Clone, Serialize)]
pub struct JobSnapshot {
    pub id: String,
    pub command: String,
    pub cwd: String,
    pub status: String, // "running" | "done" | "failed" | "killed"
    pub exit_code: Option<i32>,
    pub started_epoch: u64,
    pub finished_epoch: Option<u64>,
    pub log_tail: String,
}

struct JobEntry {
    snap: JobSnapshot,
    pid: Option<u32>,
}

/// Per-`McpState` registry of async background shell jobs.
#[derive(Clone, Default)]
pub struct JobStore {
    jobs: Arc<Mutex<HashMap<String, JobEntry>>>,
}

impl JobStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start_job(&self, command: String, cwd: String) -> Result<JobSnapshot, String> {
        if command.trim().is_empty() {
            return Err("command is required".into());
        }
        if command.len() > 32 * 1024 {
            return Err("command is too long".into());
        }
        // Same catastrophic-command deny-list as `run_command`, independent of
        // approval: background execution is not a deny-list bypass.
        if let Some(reason) = super::exec::blocked_reason(&command) {
            return Err(format!("command refused by safety deny-list: {reason}"));
        }
        {
            let map = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            let running = map.values().filter(|j| j.snap.status == "running").count();
            if running >= 4 {
                return Err("too many running background jobs (max 4 concurrent)".into());
            }
        }
        let cwd_path = Path::new(&cwd);
        if !cwd_path.is_absolute() || !cwd_path.is_dir() {
            return Err(format!("invalid working directory: {cwd}"));
        }
        let sandbox = super::exec_sandbox::SandboxMode::from_env();
        let sandbox_root = if sandbox.is_container() {
            let root_str = std::env::var("CARBON_MCP_EXEC_SANDBOX_ROOT")
                .ok()
                .or_else(|| std::env::var("CARBON_MCP_WORKSPACE").ok())
                .ok_or_else(|| {
                    "container sandbox requires CARBON_MCP_EXEC_SANDBOX_ROOT or CARBON_MCP_WORKSPACE for background jobs"
                        .to_string()
                })?;
            super::exec::cwd_within_workspace(&root_str, &cwd)?;
            Some(
                Path::new(&root_str)
                    .canonicalize()
                    .map_err(|e| format!("sandbox root unavailable '{root_str}': {e}"))?,
            )
        } else {
            if !crate::features::host::files::is_safe_path(cwd_path) {
                return Err(format!("invalid working directory: {cwd}"));
            }
            None
        };
        let id = format!(
            "job-{}-{}",
            now_secs() % 100_000,
            rand_core::OsRng.next_u32() % 10_000
        );
        let snap = JobSnapshot {
            id: id.clone(),
            command: command.clone(),
            cwd: cwd.clone(),
            status: "running".into(),
            exit_code: None,
            started_epoch: now_secs(),
            finished_epoch: None,
            log_tail: String::new(),
        };
        {
            let mut map = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
            if map.len() >= MAX_JOBS {
                if let Some(oldest) = map
                    .iter()
                    .filter(|(_, j)| j.snap.status != "running")
                    .min_by_key(|(_, j)| j.snap.started_epoch)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest);
                }
            }
            map.insert(
                id.clone(),
                JobEntry {
                    snap: snap.clone(),
                    pid: None,
                },
            );
        }

        let jobs_arc = self.jobs.clone();
        let job_id = id.clone();
        tokio::spawn(async move {
            let mut sandbox_name: Option<String> = None;
            let mut cmd = if let Some(root) = sandbox_root {
                let name = super::exec_sandbox::new_container_name();
                let workdir = Path::new(&cwd)
                    .canonicalize()
                    .unwrap_or_else(|_| std::path::PathBuf::from(&cwd));
                let args = match super::exec_sandbox::build_run_args(
                    &super::exec_sandbox::sandbox_image(),
                    &name,
                    &root.to_string_lossy(),
                    &workdir.to_string_lossy(),
                    &command,
                    &[],
                    super::exec_sandbox::sandbox_memory_bytes(),
                    super::exec_sandbox::sandbox_pids_limit(),
                ) {
                    Ok(a) => a,
                    Err(e) => {
                        let mut map = jobs_arc.lock().unwrap_or_else(|e| e.into_inner());
                        if let Some(j) = map.get_mut(&job_id) {
                            j.snap.status = "failed".into();
                            j.snap.finished_epoch = Some(now_secs());
                            j.snap.log_tail = e;
                        }
                        return;
                    }
                };
                sandbox_name = Some(name);
                let mut c = Command::new("docker");
                c.args(&args);
                c.env_clear();
                c.env("PATH", super::exec_sandbox::DOCKER_LAUNCHER_PATH);
                if let Ok(home) = std::env::var("HOME") {
                    c.env("HOME", home);
                }
                c
            } else {
                eprintln!(
                    "WARNING: EXEC_SANDBOX_DISABLED — running background job directly on host (CARBON_MCP_EXEC_SANDBOX=host)"
                );
                let mut c = Command::new("/bin/sh");
                c.arg("-lc").arg(&command);
                c
            };
            cmd.current_dir(&cwd)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true);
            #[cfg(unix)]
            cmd.process_group(0);

            let Ok(mut child) = cmd.spawn() else {
                let mut map = jobs_arc.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(j) = map.get_mut(&job_id) {
                    j.snap.status = "failed".into();
                    j.snap.finished_epoch = Some(now_secs());
                    j.snap.log_tail = "failed to spawn command".into();
                }
                return;
            };
            let pid = child.id();
            {
                let mut map = jobs_arc.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(j) = map.get_mut(&job_id) {
                    j.pid = pid;
                }
            }

            let buf = Arc::new(Mutex::new(VecDeque::<u8>::new()));
            let push_stream = |mut s: tokio::process::ChildStdout, b: Arc<Mutex<VecDeque<u8>>>| {
                tokio::spawn(async move {
                    let mut chunk = [0u8; 4096];
                    while let Ok(n) = s.read(&mut chunk).await {
                        if n == 0 {
                            break;
                        }
                        let mut q = b.lock().unwrap_or_else(|e| e.into_inner());
                        for &byte in &chunk[..n] {
                            if q.len() >= MAX_LOG_BYTES {
                                q.pop_front();
                            }
                            q.push_back(byte);
                        }
                    }
                })
            };
            let push_err = |mut s: tokio::process::ChildStderr, b: Arc<Mutex<VecDeque<u8>>>| {
                tokio::spawn(async move {
                    let mut chunk = [0u8; 4096];
                    while let Ok(n) = s.read(&mut chunk).await {
                        if n == 0 {
                            break;
                        }
                        let mut q = b.lock().unwrap_or_else(|e| e.into_inner());
                        for &byte in &chunk[..n] {
                            if q.len() >= MAX_LOG_BYTES {
                                q.pop_front();
                            }
                            q.push_back(byte);
                        }
                    }
                })
            };
            let t1 = child.stdout.take().map(|s| push_stream(s, buf.clone()));
            let t2 = child.stderr.take().map(|s| push_err(s, buf.clone()));
            // Hard wall-clock ceiling so a background job cannot run forever.
            let status =
                match tokio::time::timeout(std::time::Duration::from_secs(30 * 60), child.wait())
                    .await
                {
                    Ok(s) => s.ok(),
                    Err(_) => {
                        if let Some(pid) = pid {
                            #[cfg(unix)]
                            unsafe {
                                libc::kill(-(pid as i32), libc::SIGKILL);
                            }
                            let _ = pid;
                        }
                        let _ = child.start_kill();
                        if let Some(name) = sandbox_name.as_deref() {
                            let _ = Command::new("docker")
                                .args(["kill", name])
                                .stdin(Stdio::null())
                                .stdout(Stdio::null())
                                .stderr(Stdio::null())
                                .spawn();
                        }
                        let _ =
                            tokio::time::timeout(std::time::Duration::from_secs(5), child.wait())
                                .await;
                        None
                    }
                };
            if let Some(t) = t1 {
                let _ = t.await;
            }
            if let Some(t) = t2 {
                let _ = t.await;
            }
            let log_bytes: Vec<u8> = buf
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .copied()
                .collect();
            let code = status.and_then(|s| s.code());
            let mut map = jobs_arc.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(j) = map.get_mut(&job_id) {
                j.snap.exit_code = code;
                j.snap.finished_epoch = Some(now_secs());
                j.snap.log_tail = String::from_utf8_lossy(&log_bytes).into_owned();
                if j.snap.status == "running" {
                    j.snap.status = if code == Some(0) { "done" } else { "failed" }.into();
                }
            }
        });

        Ok(snap)
    }

    pub fn list_jobs(&self) -> Vec<JobSnapshot> {
        let map = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let mut out: Vec<JobSnapshot> = map.values().map(|j| j.snap.clone()).collect();
        out.sort_by_key(|j| std::cmp::Reverse(j.started_epoch));
        out
    }

    pub fn get_job(&self, id: &str) -> Option<JobSnapshot> {
        self.jobs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .map(|j| j.snap.clone())
    }

    pub fn kill_job(&self, id: &str) -> bool {
        let mut map = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        let Some(j) = map.get_mut(id) else {
            return false;
        };
        if let Some(pid) = j.pid {
            #[cfg(unix)]
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
            let _ = pid;
        }
        j.snap.status = "killed".into();
        j.snap.finished_epoch = Some(now_secs());
        true
    }
}
