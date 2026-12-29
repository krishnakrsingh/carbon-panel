//! ACME v2 protocol, JWS signing, RSA JWK, and HTTP transport helpers.
//! Extracted from `edge/acme.rs`.

use sha2::Digest;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use super::acme::{
    account_key_path, ensure_acme_dir, load_account, save_account, set_private, AcmeAccount,
    DEFAULT_DIRECTORY, STAGING_DIRECTORY,
};
use crate::core::time::now_secs;

pub(super) fn run(cmd: &str, args: &[&str], stdin: Option<&[u8]>) -> Result<String, String> {
    let mut c = Command::new(cmd);
    c.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    if stdin.is_some() {
        c.stdin(Stdio::piped());
    } else {
        c.stdin(Stdio::null());
    }
    let mut child = c.spawn().map_err(|e| format!("failed to run {cmd}: {e}"))?;
    if let Some(input) = stdin {
        use std::io::Write;
        if let Some(mut sin) = child.stdin.take() {
            sin.write_all(input).map_err(|e| e.to_string())?;
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let out_s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return Err(if err.is_empty() { out_s } else { err });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub(super) fn ensure_account_key() -> Result<PathBuf, String> {
    ensure_acme_dir()?;
    let p = account_key_path();
    if p.exists() {
        return Ok(p);
    }
    run(
        "openssl",
        &["genrsa", "-out", &p.to_string_lossy(), "2048"],
        None,
    )?;
    set_private(&p);
    Ok(p)
}

// ---------- base64url / JWS ----------

pub(super) fn b64url(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let mut acc: u32 = 0;
        for (i, b) in chunk.iter().enumerate() {
            acc |= (*b as u32) << (16 - 8 * i);
        }
        out.push(A[((acc >> 18) & 63) as usize] as char);
        out.push(A[((acc >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(A[((acc >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            out.push(A[(acc & 63) as usize] as char);
        }
    }
    out
}

pub(super) fn b64url_json(v: &serde_json::Value) -> Result<String, String> {
    Ok(b64url(
        serde_json::to_string(v)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    ))
}

pub(super) fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let clean: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if !clean.len().is_multiple_of(2) {
        return None;
    }
    (0..clean.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).ok())
        .collect()
}

pub(super) fn rsa_jwk(key_path: &Path) -> Result<serde_json::Value, String> {
    let text = run(
        "openssl",
        &["rsa", "-in", &key_path.to_string_lossy(), "-noout", "-text"],
        None,
    )?;
    let mut modulus_hex = String::new();
    let mut in_mod = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("modulus:") {
            in_mod = true;
            continue;
        }
        if t.starts_with("publicExponent:") {
            break;
        }
        if in_mod {
            modulus_hex.push_str(&t.replace(':', ""));
        }
    }
    if modulus_hex.is_empty() {
        return Err("could not read RSA modulus".into());
    }
    let mut n_bytes = hex_decode(&modulus_hex).ok_or("bad modulus hex")?;
    if n_bytes.len() > 1 && n_bytes[0] == 0 {
        n_bytes.remove(0);
    }
    let e_val: u64 = text
        .lines()
        .find(|l| l.contains("publicExponent:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|n| n.parse().ok())
        .unwrap_or(65537);
    let mut e_bytes = Vec::new();
    let mut v = e_val;
    while v > 0 {
        e_bytes.insert(0, (v & 0xff) as u8);
        v >>= 8;
    }
    if e_bytes.is_empty() {
        e_bytes.push(1);
    }
    Ok(serde_json::json!({"kty":"RSA","n":b64url(&n_bytes),"e":b64url(&e_bytes)}))
}

pub(super) fn jwk_thumbprint(jwk: &serde_json::Value) -> Result<String, String> {
    let canon = serde_json::json!({"e":jwk["e"],"kty":jwk["kty"],"n":jwk["n"]});
    let bytes = serde_json::to_string(&canon).map_err(|e| e.to_string())?;
    Ok(b64url(&sha2::Sha256::digest(bytes.as_bytes())))
}

pub(super) fn sign_rs256(key_path: &Path, signing_input: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = Command::new("openssl")
        .args(["dgst", "-sha256", "-sign", &key_path.to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("openssl sign: {e}"))?;
    if let Some(mut sin) = child.stdin.take() {
        use std::io::Write;
        sin.write_all(signing_input).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(out.stdout)
}

pub(super) struct HttpResp {
    pub(super) status: u16,
    pub(super) body: String,
    pub(super) nonce: String,
    pub(super) location: String,
}

pub(super) fn http_request(
    method: &str,
    url: &str,
    body: Option<&str>,
    content_type: Option<&str>,
) -> Result<HttpResp, String> {
    let mut args: Vec<String> = vec![
        "-sS".into(),
        "--max-time".into(),
        "30".into(),
        "-X".into(),
        method.into(),
        "-H".into(),
        "Accept: application/json, application/problem+json, */*".into(),
        "-i".into(),
    ];
    if let Some(ct) = content_type {
        args.push("-H".into());
        args.push(format!("Content-Type: {ct}"));
    }
    if let Some(b) = body {
        args.push("--data-binary".into());
        args.push(b.to_string());
    }
    args.push(url.into());
    let out = Command::new("curl")
        .args(&args)
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    let raw = String::from_utf8_lossy(&out.stdout).to_string();
    // parse last HTTP header block
    let mut header_part = String::new();
    let mut body_part = raw.clone();
    let sep = "\r\n\r\n";
    let mut rest = raw.as_str();
    while let Some(p) = rest.find(sep) {
        let h = &rest[..p];
        let b = &rest[p + 4..];
        if h.starts_with("HTTP/") {
            header_part = h.to_string();
            body_part = b.to_string();
            rest = b;
            if !rest.starts_with("HTTP/") {
                break;
            }
        } else {
            break;
        }
    }
    if header_part.is_empty() {
        if let Some(p) = raw.rfind(sep) {
            header_part = raw[..p].to_string();
            body_part = raw[p + 4..].to_string();
        }
    }
    let status = header_part
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|s| s.parse::<u16>().ok())
        .unwrap_or(500);
    let mut nonce = String::new();
    let mut location = String::new();
    for line in header_part.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.starts_with("replay-nonce:") {
            nonce = line
                .split_once(':')
                .map(|x| x.1)
                .unwrap_or("")
                .trim()
                .to_string();
        }
        if lower.starts_with("location:") {
            location = line
                .split_once(':')
                .map(|x| x.1)
                .unwrap_or("")
                .trim()
                .to_string();
        }
    }
    Ok(HttpResp {
        status,
        body: body_part,
        nonce,
        location,
    })
}

pub(super) fn acme_directory(directory: &str) -> Result<serde_json::Value, String> {
    let r = http_request("GET", directory, None, None)?;
    if r.status >= 400 {
        return Err(format!(
            "directory fetch failed: HTTP {}: {}",
            r.status, r.body
        ));
    }
    serde_json::from_str(&r.body).map_err(|e| format!("bad directory json: {e}"))
}

pub(super) fn acme_nonce(directory: &serde_json::Value) -> Result<String, String> {
    let url = directory
        .get("newNonce")
        .and_then(|v| v.as_str())
        .ok_or("directory missing newNonce")?;
    let r = http_request("HEAD", url, None, None)?;
    if !r.nonce.is_empty() {
        return Ok(r.nonce);
    }
    let r2 = http_request("GET", url, None, None)?;
    if !r2.nonce.is_empty() {
        return Ok(r2.nonce);
    }
    Err("could not get ACME nonce".into())
}

pub(super) fn acme_jws(
    key_path: &Path,
    jwk: &serde_json::Value,
    kid: Option<&str>,
    url: &str,
    nonce: &str,
    payload_b64: &str,
) -> Result<String, String> {
    let protected = if let Some(k) = kid {
        serde_json::json!({"alg":"RS256","kid":k,"nonce":nonce,"url":url})
    } else {
        serde_json::json!({"alg":"RS256","jwk":jwk,"nonce":nonce,"url":url})
    };
    let protected_b64 = b64url_json(&protected)?;
    let signing_input = format!("{protected_b64}.{payload_b64}");
    let sig = sign_rs256(key_path, signing_input.as_bytes())?;
    serde_json::to_string(&serde_json::json!({"protected":protected_b64,"payload":payload_b64,"signature":b64url(&sig)})).map_err(|e| e.to_string())
}

pub(super) fn acme_post(
    key_path: &Path,
    jwk: &serde_json::Value,
    kid: Option<&str>,
    url: &str,
    nonce: &mut String,
    payload: Option<&serde_json::Value>,
) -> Result<HttpResp, String> {
    let payload_b64 = match payload {
        Some(v) => b64url_json(v)?,
        None => String::new(), // POST-as-GET
    };
    let body = acme_jws(key_path, jwk, kid, url, nonce, &payload_b64)?;
    let r = http_request("POST", url, Some(&body), Some("application/jose+json"))?;
    if !r.nonce.is_empty() {
        *nonce = r.nonce.clone();
    }
    // one badNonce retry
    if r.status == 400 && r.body.contains("badNonce") && !r.nonce.is_empty() {
        let body2 = acme_jws(key_path, jwk, kid, url, &r.nonce, &payload_b64)?;
        let r2 = http_request("POST", url, Some(&body2), Some("application/jose+json"))?;
        if !r2.nonce.is_empty() {
            *nonce = r2.nonce.clone();
        }
        return Ok(r2);
    }
    Ok(r)
}

pub(super) fn post_as_get(
    key_path: &Path,
    kid: &str,
    url: &str,
    nonce: &mut String,
) -> Result<HttpResp, String> {
    acme_post(
        key_path,
        &serde_json::json!({}),
        Some(kid),
        url,
        nonce,
        None,
    )
}

pub(super) fn ensure_account_registered(
    key_path: &Path,
    jwk: &serde_json::Value,
    dir: &serde_json::Value,
    nonce: &mut String,
    email: &str,
) -> Result<String, String> {
    let new_acct = dir
        .get("newAccount")
        .and_then(|v| v.as_str())
        .ok_or("directory missing newAccount")?;
    let payload = serde_json::json!({
        "termsOfServiceAgreed": true,
        "contact": [format!("mailto:{email}")]
    });
    let r = acme_post(key_path, jwk, None, new_acct, nonce, Some(&payload))?;
    if r.status >= 400 {
        return Err(format!(
            "account registration failed: HTTP {}: {}",
            r.status, r.body
        ));
    }
    // Location header is the account URL (kid)
    if !r.location.is_empty() {
        return Ok(r.location);
    }
    // some servers return it in body "url" or we can query
    Err("account registered but no Location header (kid) returned".into())
}

/// ACME directory URL: staging is fixed; for production allow a local override
/// (`CARBON_ACME_DIRECTORY`) so the flow can be tested against a mock CA.
pub(super) fn acme_directory_url(staging: bool) -> String {
    if staging {
        return STAGING_DIRECTORY.to_string();
    }
    std::env::var("CARBON_ACME_DIRECTORY")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_DIRECTORY.to_string())
}

pub(super) fn find_or_register_account(
    key_path: &Path,
    email: &str,
    staging: bool,
) -> Result<(AcmeAccount, serde_json::Value, String, String), String> {
    let directory_url = acme_directory_url(staging);
    let directory_url = directory_url.as_str();
    let jwk = rsa_jwk(key_path)?;
    let dir = acme_directory(directory_url)?;
    let mut nonce = acme_nonce(&dir)?;
    let mut acct = load_account();
    let kid =
        if acct.account_url.is_some() && acct.email == email && acct.directory == directory_url {
            acct.account_url.clone().unwrap()
        } else {
            let kid = ensure_account_registered(key_path, &jwk, &dir, &mut nonce, email)?;
            acct = AcmeAccount {
                email: email.to_string(),
                directory: directory_url.to_string(),
                account_url: Some(kid.clone()),
                created_epoch: now_secs(),
            };
            save_account(&acct)?;
            kid
        };
    Ok((acct, dir, kid, nonce))
}
