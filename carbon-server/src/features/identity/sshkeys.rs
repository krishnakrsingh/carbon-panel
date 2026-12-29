//! SSH authorised_keys manager (TERM-04, single-operator edition).
//!
//! Manages the *current user's* `~/.ssh/authorized_keys` only — no OS user
//! CRUD (that stays in the terminal via `useradd`, with sudo, deliberately).
//! Add/remove are pure text transforms (unit-tested); fingerprints match
//! `ssh-keygen -lf` format: `SHA256:<base64 sha256 of the key blob>`.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{fs, path::PathBuf};

const ALLOWED_TYPES: &[&str] = &[
    "ssh-rsa",
    "ssh-ed25519",
    "ecdsa-sha2-nistp256",
    "ecdsa-sha2-nistp384",
    "ecdsa-sha2-nistp521",
    "sk-ssh-ed25519@openssh.com",
    "sk-ecdsa-sha2-nistp256@openssh.com",
];

#[derive(Clone, Serialize)]
pub struct SshKey {
    pub index: usize,
    pub key_type: String,
    pub comment: String,
    pub fingerprint: String,
    pub key_prefix: String,
    /// Full public-key blob (public material — needed by the UI to remove this key).
    pub key: String,
}

pub fn ssh_dir() -> PathBuf {
    let home = crate::platform::paths::default_home_string();
    PathBuf::from(home).join(".ssh")
}

pub fn authorized_keys_path() -> PathBuf {
    ssh_dir().join("authorized_keys")
}

fn fingerprint(b64key: &str) -> String {
    // Decode standard base64 (with padding tolerance) via a tiny decoder.
    match base64_decode(b64key) {
        Some(bytes) => {
            let mut hasher = Sha256::new();
            hasher.update(&bytes);
            format!(
                "SHA256:{}",
                base64_encode(&hasher.finalize()).trim_end_matches('=')
            )
        }
        None => "SHA256:invalid".to_string(),
    }
}

fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut vals = Vec::new();
    for b in input.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        vals.push(v);
    }
    let mut out = Vec::new();
    for chunk in vals.chunks(4) {
        let mut acc: u32 = 0;
        for (i, v) in chunk.iter().enumerate() {
            acc |= (*v as u32) << (18 - 6 * i);
        }
        let n = chunk.len();
        if n >= 2 {
            out.push(((acc >> 16) & 0xff) as u8);
        }
        if n >= 3 {
            out.push(((acc >> 8) & 0xff) as u8);
        }
        if n == 4 {
            out.push((acc & 0xff) as u8);
        }
    }
    Some(out)
}

fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let mut acc: u32 = 0;
        for (i, b) in chunk.iter().enumerate() {
            acc |= (*b as u32) << (16 - 8 * i);
        }
        out.push(ALPHABET[((acc >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((acc >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[((acc >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(acc & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

/// Parse one authorised_keys line into (type, key, comment). None if invalid.
pub fn parse_key_line(line: &str) -> Option<(String, String, String)> {
    let mut parts = line.split_whitespace();
    let key_type = parts.next()?.to_string();
    if !ALLOWED_TYPES.contains(&key_type.as_str()) {
        return None;
    }
    let key = parts.next()?.to_string();
    if key.len() < 16
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/' || b == b'=')
    {
        return None;
    }
    let comment = parts.collect::<Vec<_>>().join(" ");
    Some((key_type, key, comment))
}

pub fn list_keys(content: &str) -> Vec<SshKey> {
    let mut out = Vec::new();
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((key_type, key, comment)) = parse_key_line(trimmed) {
            out.push(SshKey {
                index: out.len(),
                fingerprint: fingerprint(&key),
                key_prefix: key.chars().take(16).collect(),
                key,
                key_type,
                comment,
            });
        }
    }
    out
}

/// Append `line` if its key blob is not already present. Returns Err(msg) on invalid/duplicate.
pub fn add_key(content: &str, line: &str) -> Result<String, String> {
    let trimmed = line.trim();
    let (_, key, _) = parse_key_line(trimmed).ok_or("invalid SSH public key line")?;
    if list_keys(content)
        .iter()
        .any(|k| content.contains(&k.key_prefix) && content.lines().any(|l| l.contains(&key)))
    {
        return Err("this key is already in authorized_keys".to_string());
    }
    let mut out = content.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(trimmed);
    out.push('\n');
    Ok(out)
}

/// Remove the line whose key blob equals `key_blob`.
pub fn remove_key(content: &str, key_blob: &str) -> Result<String, String> {
    let mut removed = false;
    let kept: Vec<&str> = content
        .lines()
        .filter(|l| {
            let is_match = parse_key_line(l.trim())
                .map(|(_, k, _)| k == key_blob)
                .unwrap_or(false);
            if is_match {
                removed = true;
            }
            !is_match
        })
        .collect();
    if !removed {
        return Err("key not found".to_string());
    }
    Ok(kept.join("\n") + "\n")
}

fn read_keys() -> String {
    fs::read_to_string(authorized_keys_path()).unwrap_or_default()
}

fn write_keys(content: &str) -> Result<(), String> {
    let dir = ssh_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let path = authorized_keys_path();
    crate::platform::paths::atomic_write(&path, content).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub async fn get_keys() -> Json<Vec<SshKey>> {
    Json(list_keys(&read_keys()))
}

#[derive(Deserialize)]
pub struct AddKeyBody {
    pub key_line: String,
}

pub async fn post_key(Json(body): Json<AddKeyBody>) -> impl IntoResponse {
    match add_key(&read_keys(), &body.key_line).and_then(|c| write_keys(&c).map(|_| c)) {
        Ok(_) => {
            crate::features::observability::activity::record("ssh", "added authorized key", "ok");
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "ok", "keys": list_keys(&read_keys()) })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct RemoveKeyBody {
    pub key_blob: String,
}

pub async fn remove_key_handler(Json(body): Json<RemoveKeyBody>) -> impl IntoResponse {
    match remove_key(&read_keys(), &body.key_blob).and_then(|c| write_keys(&c).map(|_| c)) {
        Ok(_) => {
            crate::features::observability::activity::record("ssh", "removed authorized key", "ok");
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "ok", "keys": list_keys(&read_keys()) })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Real ed25519 public key line shape (blob decodes to SSH wire format).
    const KEY1: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOaqKLsabgH5C9okWi0dh2l9GKJl operator@laptop";
    const KEY2: &str = "ssh-rsa AAAAB3NzaC1yc2EAAAADAQABAAABAQDtesttesttesttesttesttesttesttesttesttesttesttesttest other@host";

    #[test]
    fn parse_and_list() {
        let content = format!("# comment\n{KEY1}\n\n{KEY2}\n");
        let keys = list_keys(&content);
        assert_eq!(keys.len(), 2);
        assert_eq!(keys[0].key_type, "ssh-ed25519");
        assert_eq!(keys[0].comment, "operator@laptop");
        assert!(keys[0].fingerprint.starts_with("SHA256:"));
        assert!(!keys[0].fingerprint.ends_with('='));
    }

    #[test]
    fn reject_garbage_lines() {
        assert!(parse_key_line("hello world").is_none());
        assert!(parse_key_line("ssh-ed25519 short").is_none());
        assert!(parse_key_line("").is_none());
        assert!(parse_key_line(
            "ssh-dss AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOaqKLsabgH5C9okWi0dh2l9GKJl"
        )
        .is_none());
    }

    #[test]
    fn add_dedupes_and_appends() {
        let once = add_key("", KEY1).unwrap();
        assert!(once.ends_with('\n'));
        assert!(add_key(&once, KEY1).is_err(), "duplicate must be rejected");
        // same blob, different comment -> still duplicate
        assert!(add_key(&once, "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOaqKLsabgH5C9okWi0dh2l9GKJl other").is_err());
        let twice = add_key(&once, KEY2).unwrap();
        assert_eq!(list_keys(&twice).len(), 2);
    }

    #[test]
    fn remove_by_blob() {
        let content = format!("{KEY1}\n{KEY2}\n");
        let blob = KEY1.split_whitespace().nth(1).unwrap();
        let after = remove_key(&content, blob).unwrap();
        let keys = list_keys(&after);
        assert_eq!(keys.len(), 1);
        assert_eq!(keys[0].key_type, "ssh-rsa");
        assert!(remove_key(&after, blob).is_err());
    }

    #[test]
    fn fingerprint_matches_ssh_keygen_format() {
        // `ssh-keygen -lf` trims trailing '=' padding from the base64 SHA256.
        let blob = KEY1.split_whitespace().nth(1).unwrap();
        let fp = fingerprint(blob);
        assert!(fp.starts_with("SHA256:"));
        assert_eq!(fp.trim_start_matches("SHA256:").len(), 43); // 32 bytes -> 43 b64 chars unpadded
    }
}
