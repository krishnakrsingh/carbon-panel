//! TLS certificate store (TLS-03/SSL-03 core).
//!
//! Single-operator certificate vault: the operator uploads a PEM certificate
//! and its PEM private key, and the panel keeps them under
//! `<config-dir>/certs/` with an `index.json` describing name, expiry,
//! SHA-256 fingerprint and creation time. This module deliberately does not
//! talk to Nginx or ACME — it only stores, lists and deletes material.
//!
//! Expiry parsing is pure Rust (small base64 + DER walk) so it can be tested
//! without OpenSSL or any extra dependency.

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Mutex};

static LOCK: Mutex<()> = Mutex::new(());

const CERT_DIR: &str = "certs";
const MAX_NAME_LEN: usize = 64;

#[derive(Clone, Serialize, Deserialize)]
pub struct CertEntry {
    pub id: String,
    pub name: String,
    pub expiry_epoch: u64,
    pub fingerprint_sha256: String,
    pub created_epoch: u64,
    pub cert_path: String,
    pub key_path: String,
    #[serde(default)]
    pub domains: Vec<String>,
    #[serde(default)]
    pub acme: bool,
    #[serde(default)]
    pub challenge: String,
}

#[derive(Deserialize)]
pub struct UploadCertBody {
    pub name: String,
    pub cert_pem: String,
    pub key_pem: String,
}

// ---------- paths / index ----------

fn certs_dir() -> PathBuf {
    crate::platform::paths::config_dir().join(CERT_DIR)
}

fn index_path() -> PathBuf {
    certs_dir().join("index.json")
}

use crate::core::time::now_secs;

fn load_index() -> Vec<CertEntry> {
    fs::read_to_string(index_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_index(entries: &[CertEntry]) -> Result<(), String> {
    let dir = certs_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let path = index_path();
    crate::platform::paths::atomic_write(
        &path,
        serde_json::to_string_pretty(entries).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    set_private_permissions(&path);
    Ok(())
}

fn set_private_permissions(path: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

// ---------- validation helpers ----------

/// Sanitise an operator-supplied certificate name to `[A-Za-z0-9_-]`.
///
/// Runs of other characters collapse to a single `-`, leading/trailing dashes
/// are trimmed. Returns `None` when nothing usable remains or the result is
/// longer than 64 characters.
pub fn sanitise_name(name: &str) -> Option<String> {
    let mut out = String::new();
    let mut pending_dash = false;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            if pending_dash && !out.is_empty() {
                out.push('-');
            }
            pending_dash = false;
            out.push(c);
        } else if !out.is_empty() {
            // '-' and every other separator collapse to one pending dash.
            pending_dash = c == '-' || !c.is_ascii_alphanumeric();
        }
    }
    if out.is_empty() || out.len() > MAX_NAME_LEN {
        return None;
    }
    Some(out)
}

/// Strict id check: alphanumerics, `-` and `_` only. Rejects dots, slashes and
/// any other path-ish characters.
pub fn is_valid_cert_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
use super::certs_pem::{base64_encode, days_from_civil, parse_der_time};
use super::certs_pem::{count_pem_blocks, count_pem_end_blocks, has_private_key_block};
pub use super::certs_pem::{parse_pem_cert_expiry, pem_fingerprint_sha256};

pub async fn list_certs() -> Json<Vec<CertEntry>> {
    let _guard = LOCK.lock().ok();
    let mut entries = load_index();
    entries.sort_by_key(|e| std::cmp::Reverse(e.created_epoch));
    Json(entries)
}

pub async fn upload_cert(Json(body): Json<UploadCertBody>) -> impl IntoResponse {
    let _guard = LOCK.lock().ok();

    let Some(name) = sanitise_name(body.name.trim()) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid certificate name (use letters, digits, '-' or '_', max 64)" })),
        )
            .into_response();
    };
    if count_pem_blocks(&body.cert_pem, "CERTIFICATE") != 1
        || count_pem_end_blocks(&body.cert_pem, "CERTIFICATE") != 1
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "cert_pem must contain exactly one CERTIFICATE block" })),
        )
            .into_response();
    }
    if !has_private_key_block(&body.key_pem) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "key_pem must contain a PRIVATE KEY block" })),
        )
            .into_response();
    }
    let Some(expiry_epoch) = parse_pem_cert_expiry(&body.cert_pem) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "could not parse certificate expiry" })),
        )
            .into_response();
    };
    let Some(fingerprint_sha256) = pem_fingerprint_sha256(&body.cert_pem) else {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "could not decode certificate" })),
        )
            .into_response();
    };

    let created_epoch = now_secs();
    let mut entries = load_index();
    let base = format!("{name}-{created_epoch}");
    let mut id = base.clone();
    let mut n = 1;
    while entries.iter().any(|e| e.id == id) {
        n += 1;
        id = format!("{base}-{n}");
    }

    let dir = certs_dir();
    if let Err(e) = fs::create_dir_all(&dir) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }

    let cert_path = dir.join(format!("{id}.crt"));
    let key_path = dir.join(format!("{id}.key"));
    if let Err(e) = fs::write(&cert_path, body.cert_pem.as_bytes())
        .and_then(|_| fs::write(&key_path, body.key_pem.as_bytes()))
    {
        let _ = fs::remove_file(&cert_path);
        let _ = fs::remove_file(&key_path);
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response();
    }
    set_private_permissions(&cert_path);
    set_private_permissions(&key_path);

    let entry = CertEntry {
        id: id.clone(),
        name: name.clone(),
        expiry_epoch,
        fingerprint_sha256,
        created_epoch,
        cert_path: cert_path.to_string_lossy().into_owned(),
        key_path: key_path.to_string_lossy().into_owned(),
        domains: Vec::new(),
        acme: false,
        challenge: String::new(),
    };
    entries.push(entry.clone());
    if let Err(e) = save_index(&entries) {
        let _ = fs::remove_file(&cert_path);
        let _ = fs::remove_file(&key_path);
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response();
    }

    crate::features::observability::activity::record(
        "certs",
        &format!("uploaded certificate {name} ({id})"),
        "ok",
    );
    (StatusCode::OK, Json(serde_json::json!(entry))).into_response()
}

/// Remove a stored certificate + key by id. Used by ACME renewal cleanup.
pub fn remove_cert_entry(id: &str) -> Result<bool, String> {
    if !is_valid_cert_id(id) {
        return Err("invalid certificate id".into());
    }
    let _guard = LOCK.lock().ok();
    let mut entries = load_index();
    let Some(pos) = entries.iter().position(|e| e.id == id) else {
        return Ok(false);
    };
    let entry = entries.remove(pos);
    let _ = fs::remove_file(&entry.cert_path);
    let _ = fs::remove_file(&entry.key_path);
    save_index(&entries)?;
    Ok(true)
}

pub async fn delete_cert(AxumPath(id): AxumPath<String>) -> impl IntoResponse {
    if !is_valid_cert_id(&id) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid certificate id" })),
        )
            .into_response();
    }
    let _guard = LOCK.lock().ok();
    let mut entries = load_index();
    let Some(pos) = entries.iter().position(|e| e.id == id) else {
        return (
            StatusCode::NOT_FOUND,
            Json(serde_json::json!({ "error": "certificate not found" })),
        )
            .into_response();
    };
    let entry = entries.remove(pos);
    let _ = fs::remove_file(&entry.cert_path);
    let _ = fs::remove_file(&entry.key_path);
    match save_index(&entries) {
        Ok(()) => {
            crate::features::observability::activity::record(
                "certs",
                &format!("deleted certificate {} ({id})", entry.name),
                "ok",
            );
            (
                StatusCode::OK,
                Json(serde_json::json!({ "status": "deleted", "id": id })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ---------- tiny DER builders ----------

    fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        if content.len() < 0x80 {
            out.push(content.len() as u8);
        } else {
            let mut len = content.len();
            let mut len_bytes = Vec::new();
            while len > 0 {
                len_bytes.insert(0, (len & 0xff) as u8);
                len >>= 8;
            }
            out.push(0x80 | len_bytes.len() as u8);
            out.extend_from_slice(&len_bytes);
        }
        out.extend_from_slice(content);
        out
    }

    fn seq(children: &[Vec<u8>]) -> Vec<u8> {
        let mut content = Vec::new();
        for child in children {
            content.extend_from_slice(child);
        }
        tlv(0x30, &content)
    }

    fn integer(v: u8) -> Vec<u8> {
        tlv(0x02, &[v])
    }

    fn utc_time(s: &str) -> Vec<u8> {
        tlv(0x17, s.as_bytes())
    }

    fn generalized_time(s: &str) -> Vec<u8> {
        tlv(0x18, s.as_bytes())
    }

    fn bit_string() -> Vec<u8> {
        tlv(0x03, &[0x00, 0xAA])
    }

    fn dummy_sig_alg() -> Vec<u8> {
        // SEQUENCE { OID 1.2.840.113549.1.1.11 (sha256WithRSAEncryption) }
        seq(&[tlv(
            0x06,
            &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b],
        )])
    }

    fn synthetic_cert_der(with_version: bool) -> Vec<u8> {
        let sig_alg = dummy_sig_alg();
        let issuer = seq(&[]);
        let validity = seq(&[
            utc_time("200101000000Z"),
            generalized_time("20990101000000Z"),
        ]);
        let mut tbs_children = Vec::new();
        if with_version {
            tbs_children.push(tlv(0xA0, &integer(2)));
        }
        tbs_children.push(integer(1));
        tbs_children.push(sig_alg.clone());
        tbs_children.push(issuer);
        tbs_children.push(validity);
        let tbs = seq(&tbs_children);
        seq(&[tbs, sig_alg, bit_string()])
    }

    fn to_pem(der: &[u8]) -> String {
        format!(
            "-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n",
            base64_encode(der)
        )
    }

    // ---------- expiry parsing ----------

    #[test]
    fn parses_generalized_time_expiry() {
        let pem = to_pem(&synthetic_cert_der(false));
        assert_eq!(parse_pem_cert_expiry(&pem), Some(4_070_908_800));
    }

    #[test]
    fn parses_with_optional_version_tag() {
        let pem = to_pem(&synthetic_cert_der(true));
        assert_eq!(parse_pem_cert_expiry(&pem), Some(4_070_908_800));
    }

    #[test]
    fn utc_time_window_rule() {
        // 49 -> 2049, 50 -> 1950 (before the epoch, so rejected).
        assert_eq!(
            parse_der_time(0x17, b"490101000000Z"),
            Some(days_from_civil(2049, 1, 1) as u64 * 86_400)
        );
        assert_eq!(parse_der_time(0x17, b"500101000000Z"), None);
    }

    #[test]
    fn fingerprint_is_stable_hex() {
        let pem = to_pem(&synthetic_cert_der(false));
        let fp = pem_fingerprint_sha256(&pem).unwrap();
        assert_eq!(fp.len(), 64);
        assert!(fp.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(fp, pem_fingerprint_sha256(&pem).unwrap());
    }

    #[test]
    fn rejects_bad_pem() {
        assert_eq!(parse_pem_cert_expiry(""), None);
        assert_eq!(parse_pem_cert_expiry("not a certificate at all"), None);
        assert_eq!(
            parse_pem_cert_expiry("-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"),
            None
        );
        // Invalid base64 body.
        assert_eq!(
            parse_pem_cert_expiry("-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n"),
            None
        );
        assert_eq!(pem_fingerprint_sha256("garbage"), None);
    }

    #[test]
    fn rejects_truncated_der() {
        let der = synthetic_cert_der(false);
        let truncated = &der[..der.len() - 7];
        let pem = to_pem(truncated);
        assert_eq!(parse_pem_cert_expiry(&pem), None);
    }

    // ---------- naming / id validation ----------

    #[test]
    fn sanitises_names() {
        assert_eq!(sanitise_name("my cert!").as_deref(), Some("my-cert"));
        assert_eq!(sanitise_name("web_01").as_deref(), Some("web_01"));
        assert_eq!(sanitise_name("  --weird--  ").as_deref(), Some("weird"));
        assert_eq!(sanitise_name(""), None);
        assert_eq!(sanitise_name("!!!"), None);
        assert_eq!(sanitise_name(&"a".repeat(65)), None);
        assert_eq!(sanitise_name(&"a".repeat(64)).unwrap().len(), 64);
    }

    #[test]
    fn validates_ids() {
        assert!(is_valid_cert_id("web-1700000000"));
        assert!(is_valid_cert_id("a_b-1"));
        assert!(!is_valid_cert_id("../x"));
        assert!(!is_valid_cert_id("a/b"));
        assert!(!is_valid_cert_id("a.b"));
        assert!(!is_valid_cert_id(""));
        assert!(!is_valid_cert_id("a b"));
    }

    #[test]
    fn detects_private_key_blocks() {
        assert!(has_private_key_block(
            "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"
        ));
        assert!(has_private_key_block(
            "-----BEGIN RSA PRIVATE KEY-----\nAAAA\n-----END RSA PRIVATE KEY-----\n"
        ));
        assert!(!has_private_key_block(
            "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n"
        ));
        assert!(!has_private_key_block(""));
    }
}
