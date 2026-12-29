use axum::{
    extract::{Path as AxumPath, Query},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Serialize)]
pub struct ProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub user: String,
    pub cpu: f64,
    pub mem: f64,
    pub rss_kb: u64,
    pub stat: String,
    pub etime: String,
    pub comm: String,
    pub args: String,
    pub protected: bool,
}

#[derive(Deserialize)]
pub struct ProcessQuery {
    pub q: Option<String>,
    pub sort: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
pub struct SignalBody {
    pub signal: Option<String>,
}

pub fn is_protected_process(pid: u32, comm: &str) -> bool {
    if pid <= 2 {
        return true;
    }
    const PROTECTED: &[&str] = &[
        "systemd",
        "carbon",
        "dockerd",
        "containerd",
        "cloudflared",
        "NetworkManager",
        "sshd",
        "dbus-daemon",
        "init",
    ];
    PROTECTED.iter().any(|p| comm.eq_ignore_ascii_case(p))
}

pub async fn list_processes(Query(q): Query<ProcessQuery>) -> impl IntoResponse {
    let filter = q.q.unwrap_or_default().to_ascii_lowercase();
    let sort_by = q.sort.unwrap_or_else(|| "cpu".to_string());
    let limit = q.limit.unwrap_or(150).min(500);

    let out = tokio::task::spawn_blocking(|| {
        Command::new("ps")
            .args([
                "-eo",
                "pid=,ppid=,user=,pcpu=,pmem=,rss=,stat=,etime=,comm=,args=",
                "--sort=-pcpu",
            ])
            .output()
    })
    .await;

    let Ok(Ok(o)) = out else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "failed to run ps" })),
        )
            .into_response();
    };

    let text = String::from_utf8_lossy(&o.stdout);
    let mut procs = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 10 {
            continue;
        }
        let Ok(pid) = parts[0].parse::<u32>() else {
            continue;
        };
        let ppid = parts[1].parse::<u32>().unwrap_or(0);
        let user = parts[2].to_string();
        let cpu = parts[3].parse::<f64>().unwrap_or(0.0);
        let mem = parts[4].parse::<f64>().unwrap_or(0.0);
        let rss_kb = parts[5].parse::<u64>().unwrap_or(0);
        let stat = parts[6].to_string();
        let etime = parts[7].to_string();
        let comm = parts[8].to_string();
        let args = parts[9..].join(" ");
        if !filter.is_empty()
            && !comm.to_ascii_lowercase().contains(&filter)
            && !args.to_ascii_lowercase().contains(&filter)
            && !user.to_ascii_lowercase().contains(&filter)
            && !pid.to_string().contains(&filter)
        {
            continue;
        }
        procs.push(ProcessInfo {
            protected: is_protected_process(pid, &comm),
            pid,
            ppid,
            user,
            cpu,
            mem,
            rss_kb,
            stat,
            etime,
            comm,
            args,
        });
    }

    match sort_by.as_str() {
        "mem" => procs.sort_by_key(|a| std::cmp::Reverse(a.rss_kb)),
        "pid" => procs.sort_by_key(|a| a.pid),
        "name" => procs.sort_by(|a, b| {
            a.comm
                .to_ascii_lowercase()
                .cmp(&b.comm.to_ascii_lowercase())
        }),
        _ => procs.sort_by(|a, b| {
            b.cpu
                .partial_cmp(&a.cpu)
                .unwrap_or(std::cmp::Ordering::Equal)
        }),
    }
    let total = procs.len();
    procs.truncate(limit);

    (
        StatusCode::OK,
        Json(serde_json::json!({ "total": total, "processes": procs })),
    )
        .into_response()
}

pub async fn signal_process(
    AxumPath(pid): AxumPath<u32>,
    Json(body): Json<SignalBody>,
) -> impl IntoResponse {
    if pid <= 2 {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": "cannot signal system PID" })),
        )
            .into_response();
    }
    let sig = body
        .signal
        .unwrap_or_else(|| "TERM".to_string())
        .to_ascii_uppercase();
    if !["TERM", "KILL", "HUP", "STOP", "CONT"].contains(&sig.as_str()) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "unsupported signal" })),
        )
            .into_response();
    }

    let comm = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "comm="])
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();

    if is_protected_process(pid, &comm) {
        return (
            StatusCode::FORBIDDEN,
            Json(serde_json::json!({ "error": format!("protected service process: {comm}") })),
        )
            .into_response();
    }

    let flag = format!("-{sig}");
    match Command::new("kill").args([&flag, &pid.to_string()]).output() {
        Ok(o) if o.status.success() => {
            crate::features::observability::activity::record("process", &format!("SIG{sig} PID {pid} ({comm})"), "ok");
            (StatusCode::OK, Json(serde_json::json!({ "status": "sent", "pid": pid, "signal": sig }))).into_response()
        }
        Ok(o) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": String::from_utf8_lossy(&o.stderr).trim().to_string() })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_protected_processes() {
        assert!(is_protected_process(1, "systemd"));
        assert!(is_protected_process(999, "carbon"));
        assert!(is_protected_process(999, "dockerd"));
        assert!(!is_protected_process(12345, "python3"));
    }
}
