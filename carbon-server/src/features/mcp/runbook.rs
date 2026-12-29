//! Persistent host Runbook / AI memory (`carbon://agent/runbook`):
//! markdown notes shared by the operator and every connected MCP agent.

use std::{fs, path::PathBuf};

const MAX_RUNBOOK_BYTES: usize = 64 * 1024;

pub fn runbook_path() -> PathBuf {
    crate::platform::paths::config_file("agent-runbook.md")
}

pub fn read_runbook() -> String {
    fs::read_to_string(runbook_path()).unwrap_or_else(|_| {
        "# Server Runbook\n\nRecord port mappings, backup buckets, deployment conventions, and \"do not touch\" rules here. Every connected MCP agent reads this automatically.\n".to_string()
    })
}

pub fn write_runbook(content: &str) -> Result<(), String> {
    if content.len() > MAX_RUNBOOK_BYTES {
        return Err("runbook exceeds 64 KiB cap".into());
    }
    let path = runbook_path();
    if let Some(p) = path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    crate::platform::paths::atomic_write(&path, content).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn append_note(note: &str) -> Result<String, String> {
    let trimmed = note.trim();
    if trimmed.is_empty() {
        return Err("note cannot be empty".into());
    }
    let mut cur = read_runbook();
    if !cur.ends_with('\n') {
        cur.push('\n');
    }
    cur.push_str(&format!("- {trimmed}\n"));
    write_runbook(&cur)?;
    Ok(cur)
}
