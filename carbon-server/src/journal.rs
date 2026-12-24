use axum::{
    extract::{
        ws::{Message, WebSocket, WebSocketUpgrade},
        Query,
    },
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Deserialize)]
pub struct JournalQuery {
    pub unit: Option<String>,
    pub priority: Option<String>,
    pub lines: Option<u32>,
    pub q: Option<String>,
}

#[derive(Serialize)]
pub struct JournalEntry {
    pub ts_ms: u64,
    pub unit: String,
    pub priority: u8,
    pub message: String,
}

fn valid_unit(u: &str) -> bool {
    !u.is_empty()
        && u.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@'))
}

pub async fn list_units() -> Json<Vec<String>> {
    let out = tokio::task::spawn_blocking(|| {
        Command::new("systemctl")
            .args([
                "list-units",
                "--type=service",
                "--all",
                "--no-legend",
                "--plain",
            ])
            .output()
    })
    .await;

    let mut units = Vec::new();
    if let Ok(Ok(o)) = out {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            if let Some(name) = line.split_whitespace().next() {
                if valid_unit(name) {
                    units.push(name.to_string());
                }
            }
        }
    }
    units.sort();
    units.dedup();
    Json(units)
}

pub async fn get_journal(Query(q): Query<JournalQuery>) -> impl IntoResponse {
    let lines = q.lines.unwrap_or(150).min(600).to_string();
    let unit = q.unit.unwrap_or_default().trim().to_string();
    let prio = q.priority.unwrap_or_default().trim().to_string();
    let search = q.q.unwrap_or_default().to_ascii_lowercase();

    let mut args = vec![
        "-n".to_string(),
        lines,
        "-o".to_string(),
        "json".to_string(),
        "--no-pager".to_string(),
    ];
    if !unit.is_empty() {
        if !valid_unit(&unit) {
            return (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "invalid unit name" })),
            )
                .into_response();
        }
        args.push("-u".to_string());
        args.push(unit);
    }
    if !prio.is_empty() && ["0", "1", "2", "3", "4", "5", "6", "7"].contains(&prio.as_str()) {
        args.push("-p".to_string());
        args.push(prio);
    }

    let out =
        tokio::task::spawn_blocking(move || Command::new("journalctl").args(&args).output()).await;
    let Ok(Ok(o)) = out else {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": "journalctl failed" })),
        )
            .into_response();
    };

    let mut entries = Vec::new();
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let msg = match v.get("MESSAGE") {
            Some(serde_json::Value::String(s)) => s.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        };
        let unit_name = v
            .get("_SYSTEMD_UNIT")
            .or_else(|| v.get("SYSLOG_IDENTIFIER"))
            .and_then(|x| x.as_str())
            .unwrap_or("system")
            .to_string();
        if !search.is_empty()
            && !msg.to_ascii_lowercase().contains(&search)
            && !unit_name.to_ascii_lowercase().contains(&search)
        {
            continue;
        }
        let ts_us = v
            .get("__REALTIME_TIMESTAMP")
            .and_then(|x| x.as_str())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        let priority = v
            .get("PRIORITY")
            .and_then(|x| x.as_str())
            .and_then(|s| s.parse::<u8>().ok())
            .unwrap_or(6);
        entries.push(JournalEntry {
            ts_ms: ts_us / 1000,
            unit: unit_name,
            priority,
            message: msg,
        });
    }
    entries.reverse();
    (
        StatusCode::OK,
        Json(serde_json::json!({ "entries": entries })),
    )
        .into_response()
}

pub async fn journal_ws(Query(q): Query<JournalQuery>, ws: WebSocketUpgrade) -> impl IntoResponse {
    let unit = q.unit.unwrap_or_default().trim().to_string();
    ws.on_upgrade(move |socket| stream_journal(unit, socket))
}

#[cfg(unix)]
async fn stream_journal(unit: String, mut socket: WebSocket) {
    use tokio::io::AsyncReadExt;
    use tokio::process::Command as TokioCommand;

    let mut args = vec!["-f", "-n", "60", "--no-pager"];
    if !unit.is_empty() && valid_unit(&unit) {
        args.push("-u");
        args.push(&unit);
    }
    let mut child = match TokioCommand::new("journalctl")
        .args(&args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            let _ = socket
                .send(Message::Text(
                    format!("journalctl spawn failed: {e}").into(),
                ))
                .await;
            return;
        }
    };
    let Some(mut stdout) = child.stdout.take() else {
        return;
    };
    let mut buf = [0u8; 4096];
    loop {
        tokio::select! {
            n = stdout.read(&mut buf) => {
                match n {
                    Ok(0) | Err(_) => break,
                    Ok(len) => {
                        let txt = String::from_utf8_lossy(&buf[..len]).to_string();
                        if socket.send(Message::Text(txt.into())).await.is_err() {
                            break;
                        }
                    }
                }
            }
            msg = socket.recv() => {
                match msg {
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
    let _ = child.kill().await;
}

#[cfg(not(unix))]
async fn stream_journal(_unit: String, mut socket: WebSocket) {
    let _ = socket
        .send(Message::Text("journalctl streaming requires Linux".into()))
        .await;
}
