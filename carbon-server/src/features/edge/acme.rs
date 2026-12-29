use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Mutex,
};

static ACME_LOCK: Mutex<()> = Mutex::new(());

const DEFAULT_DIRECTORY: &str = "https://acme-v02.api.letsencrypt.org/directory";
const STAGING_DIRECTORY: &str = "https://acme-staging-v02.api.letsencrypt.org/directory";

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct AcmeAccount {
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub directory: String,
    #[serde(default)]
    pub account_url: Option<String>,
    #[serde(default)]
    pub created_epoch: u64,
}

#[derive(Deserialize)]
pub struct SaveAccountBody {
    pub email: String,
    #[serde(default)]
    pub staging: bool,
}

#[derive(Deserialize)]
pub struct IssueBody {
    /// Domains to include (first is the primary / CN).
    pub domains: Vec<String>,
    /// "http-01" (default) or "dns-01" (requires Cloudflare config).
    #[serde(default = "default_challenge")]
    pub challenge: String,
    /// Optional: apply the issued cert to this site id.
    #[serde(default)]
    pub site_id: Option<String>,
    /// Optional: use staging directory.
    #[serde(default)]
    pub staging: bool,
}

fn default_challenge() -> String {
    "http-01".to_string()
}

use crate::core::time::now_secs;
fn acme_dir() -> PathBuf {
    crate::platform::paths::config_dir().join("acme")
}
fn account_key_path() -> PathBuf {
    acme_dir().join("account.key")
}
fn account_json_path() -> PathBuf {
    acme_dir().join("account.json")
}

fn ensure_acme_dir() -> Result<(), String> {
    fs::create_dir_all(acme_dir()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(acme_dir(), fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

fn load_account() -> AcmeAccount {
    fs::read_to_string(account_json_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
fn save_account(a: &AcmeAccount) -> Result<(), String> {
    ensure_acme_dir()?;
    let p = account_json_path();
    fs::write(
        &p,
        serde_json::to_string_pretty(a).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    set_private(&p);
    Ok(())
}
fn set_private(p: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = p;
    }
}

fn run(cmd: &str, args: &[&str], stdin: Option<&[u8]>) -> Result<String, String> {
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

fn ensure_account_key() -> Result<PathBuf, String> {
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

fn b64url(data: &[u8]) -> String {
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

fn b64url_json(v: &serde_json::Value) -> Result<String, String> {
    Ok(b64url(
        serde_json::to_string(v)
            .map_err(|e| e.to_string())?
            .as_bytes(),
    ))
}

fn hex_decode(s: &str) -> Option<Vec<u8>> {
    let clean: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if !clean.len().is_multiple_of(2) {
        return None;
    }
    (0..clean.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).ok())
        .collect()
}

fn rsa_jwk(key_path: &Path) -> Result<serde_json::Value, String> {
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

fn jwk_thumbprint(jwk: &serde_json::Value) -> Result<String, String> {
    let canon = serde_json::json!({"e":jwk["e"],"kty":jwk["kty"],"n":jwk["n"]});
    let bytes = serde_json::to_string(&canon).map_err(|e| e.to_string())?;
    Ok(b64url(&sha2::Sha256::digest(bytes.as_bytes())))
}

fn sign_rs256(key_path: &Path, signing_input: &[u8]) -> Result<Vec<u8>, String> {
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

struct HttpResp {
    status: u16,
    body: String,
    nonce: String,
    location: String,
}

fn http_request(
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

fn acme_directory(directory: &str) -> Result<serde_json::Value, String> {
    let r = http_request("GET", directory, None, None)?;
    if r.status >= 400 {
        return Err(format!(
            "directory fetch failed: HTTP {}: {}",
            r.status, r.body
        ));
    }
    serde_json::from_str(&r.body).map_err(|e| format!("bad directory json: {e}"))
}

fn acme_nonce(directory: &serde_json::Value) -> Result<String, String> {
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

fn acme_jws(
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

fn acme_post(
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

fn post_as_get(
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

fn ensure_account_registered(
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
fn acme_directory_url(staging: bool) -> String {
    if staging {
        return STAGING_DIRECTORY.to_string();
    }
    std::env::var("CARBON_ACME_DIRECTORY")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| DEFAULT_DIRECTORY.to_string())
}

fn find_or_register_account(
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

fn dns01_txt_name(domain: &str) -> String {
    format!("_acme-challenge.{domain}")
}

fn cloudflare_find_zone_id(
    domain: &str,
) -> Result<(crate::features::edge::tunnel::CloudflareConfig, String), String> {
    let cfg = crate::features::edge::tunnel::load_cf_config()
        .ok_or("Cloudflare is not configured (needed for DNS-01)")?;
    // try exact zone_name match, else walk up labels
    let mut candidate = domain.to_ascii_lowercase();
    loop {
        if candidate == cfg.zone_name.to_ascii_lowercase() {
            return Ok((cfg.clone(), cfg.zone_id.clone()));
        }
        if let Some(pos) = candidate.find('.') {
            candidate = candidate[pos + 1..].to_string();
            if !candidate.contains('.') {
                break;
            }
        } else {
            break;
        }
    }
    // fallback: use configured zone (common case: subdomain of configured zone)
    if domain
        .to_ascii_lowercase()
        .ends_with(&format!(".{}", cfg.zone_name.to_ascii_lowercase()))
        || domain.eq_ignore_ascii_case(&cfg.zone_name)
    {
        return Ok((cfg.clone(), cfg.zone_id.clone()));
    }
    Err(format!(
        "domain {domain} is not under configured Cloudflare zone {}",
        cfg.zone_name
    ))
}

fn cloudflare_create_txt(domain: &str, value: &str) -> Result<String, String> {
    let (cfg, zone_id) = cloudflare_find_zone_id(domain)?;
    let name = dns01_txt_name(domain);
    let resp = crate::features::edge::tunnel::cf_request(
        &cfg,
        "POST",
        &format!("/zones/{zone_id}/dns_records"),
        Some(serde_json::json!({
            "type": "TXT", "name": name, "content": value, "ttl": 120
        })),
    )?;
    let id = resp
        .pointer("/result/id")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if id.is_empty() {
        return Err(format!("Cloudflare did not return a record id: {resp}"));
    }
    Ok(id)
}

fn cloudflare_delete_txt(domain: &str, record_id: &str) -> Result<(), String> {
    let (cfg, zone_id) = cloudflare_find_zone_id(domain)?;
    let _ = crate::features::edge::tunnel::cf_request(
        &cfg,
        "DELETE",
        &format!("/zones/{zone_id}/dns_records/{record_id}"),
        None,
    )?;
    Ok(())
}

fn write_http01_token(docroot: &str, token: &str, key_auth: &str) -> Result<PathBuf, String> {
    let dir = Path::new(docroot)
        .join(".well-known")
        .join("acme-challenge");
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create challenge dir: {e}"))?;
    let p = dir.join(token);
    fs::write(&p, key_auth).map_err(|e| format!("cannot write challenge token: {e}"))?;
    Ok(p)
}

fn cleanup_http01_token(path: &Path) {
    let _ = fs::remove_file(path);
}

fn wait_for_auth_valid(
    key_path: &Path,
    kid: &str,
    auth_url: &str,
    nonce: &mut String,
) -> Result<(), String> {
    for _ in 0..30 {
        let r = post_as_get(key_path, kid, auth_url, nonce)?;
        if r.status >= 400 {
            return Err(format!("auth poll failed: HTTP {}: {}", r.status, r.body));
        }
        let v: serde_json::Value = serde_json::from_str(&r.body).map_err(|e| e.to_string())?;
        match v.get("status").and_then(|s| s.as_str()).unwrap_or("") {
            "valid" => return Ok(()),
            "invalid" => return Err(format!("authorization invalid: {}", r.body)),
            "deactivated" => return Err("authorization deactivated".into()),
            _ => std::thread::sleep(std::time::Duration::from_secs(2)),
        }
    }
    Err("authorization did not become valid in time".into())
}

fn poll_order_ready(
    key_path: &Path,
    kid: &str,
    order_url: &str,
    nonce: &mut String,
) -> Result<serde_json::Value, String> {
    for _ in 0..30 {
        let r = post_as_get(key_path, kid, order_url, nonce)?;
        if r.status >= 400 {
            return Err(format!("order poll failed: HTTP {}: {}", r.status, r.body));
        }
        let v: serde_json::Value = serde_json::from_str(&r.body).map_err(|e| e.to_string())?;
        match v.get("status").and_then(|s| s.as_str()).unwrap_or("") {
            "ready" | "valid" => return Ok(v),
            "invalid" => return Err(format!("order invalid: {}", r.body)),
            _ => std::thread::sleep(std::time::Duration::from_secs(2)),
        }
    }
    Err("order did not become ready in time".into())
}

fn generate_domain_key_and_csr(
    domains: &[String],
    out_dir: &Path,
) -> Result<(PathBuf, String), String> {
    fs::create_dir_all(out_dir).map_err(|e| e.to_string())?;
    let key_path = out_dir.join("domain.key");
    let csr_path = out_dir.join("domain.csr");
    let conf_path = out_dir.join("openssl.cnf");
    run(
        "openssl",
        &["genrsa", "-out", &key_path.to_string_lossy(), "2048"],
        None,
    )
    .map_err(|e| format!("openssl genrsa: {e}"))?;
    set_private(&key_path);
    // build openssl config with SANs
    let mut conf = String::from("[req]\ndistinguished_name=req_distinguished_name\nreq_extensions=v3_req\nprompt=no\n[req_distinguished_name]\n");
    conf.push_str(&format!(
        "CN={}\n[v3_req]\nsubjectAltName=@alt_names\n[alt_names]\n",
        domains[0]
    ));
    for (i, d) in domains.iter().enumerate() {
        conf.push_str(&format!("DNS.{}={}\n", i + 1, d));
    }
    fs::write(&conf_path, conf).map_err(|e| e.to_string())?;
    run(
        "openssl",
        &[
            "req",
            "-new",
            "-key",
            &key_path.to_string_lossy(),
            "-out",
            &csr_path.to_string_lossy(),
            "-config",
            &conf_path.to_string_lossy(),
        ],
        None,
    )
    .map_err(|e| format!("openssl req CSR: {e}"))?;
    // DER for ACME finalize (pass -config again: some OpenSSL builds fail
    // without a readable config even for a straightforward PEM->DER convert).
    let der_path = out_dir.join("domain.der");
    run(
        "openssl",
        &[
            "req",
            "-in",
            &csr_path.to_string_lossy(),
            "-outform",
            "DER",
            "-out",
            &der_path.to_string_lossy(),
            "-config",
            &conf_path.to_string_lossy(),
        ],
        None,
    )
    .map_err(|e| format!("openssl req PEM->DER: {e}"))?;
    let der = fs::read(&der_path).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(&conf_path);
    let _ = fs::remove_file(&csr_path);
    let _ = fs::remove_file(&der_path);
    Ok((key_path, b64url(&der)))
}

fn store_issued_cert(
    name: &str,
    domains: &[String],
    challenge: &str,
    cert_pem: &str,
    key_pem: &str,
) -> Result<crate::features::edge::certs::CertEntry, String> {
    let safe =
        crate::features::edge::certs::sanitise_name(name).ok_or("invalid certificate name")?;
    let expiry = crate::features::edge::certs::parse_pem_cert_expiry(cert_pem)
        .ok_or("could not parse certificate expiry")?;
    let fp = crate::features::edge::certs::pem_fingerprint_sha256(cert_pem)
        .ok_or("could not fingerprint certificate")?;
    let dir = crate::platform::paths::config_dir().join("certs");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
    }
    let now = now_secs();
    let mut id = format!("{safe}-{now}");
    let mut cert_path = dir.join(format!("{id}.crt"));
    let mut n = 2u32;
    while cert_path.exists() {
        id = format!("{safe}-{now}-{n}");
        cert_path = dir.join(format!("{id}.crt"));
        n += 1;
    }
    let key_path = dir.join(format!("{id}.key"));
    fs::write(&cert_path, cert_pem).map_err(|e| e.to_string())?;
    fs::write(&key_path, key_pem).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&cert_path, fs::Permissions::from_mode(0o644));
        let _ = fs::set_permissions(&key_path, fs::Permissions::from_mode(0o600));
    }
    let entry = crate::features::edge::certs::CertEntry {
        id: id.clone(),
        name: safe,
        expiry_epoch: expiry,
        fingerprint_sha256: fp,
        created_epoch: now,
        cert_path: cert_path.to_string_lossy().into_owned(),
        key_path: key_path.to_string_lossy().into_owned(),
        domains: domains.to_vec(),
        acme: true,
        challenge: challenge.to_string(),
    };
    // update index
    let index_path = dir.join("index.json");
    let mut entries: Vec<crate::features::edge::certs::CertEntry> = fs::read_to_string(&index_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    entries.insert(0, entry.clone());
    fs::write(
        &index_path,
        serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&index_path, fs::Permissions::from_mode(0o600));
    }
    Ok(entry)
}

fn apply_cert_to_site(
    site_id: &str,
    cert: &crate::features::edge::certs::CertEntry,
) -> Result<String, String> {
    crate::features::sites::vhosts::apply_site_ssl(site_id, &cert.cert_path, &cert.key_path)
}

pub fn issue_certificate(body: IssueBody) -> Result<serde_json::Value, String> {
    let _guard = ACME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if body.domains.is_empty() {
        return Err("at least one domain is required".into());
    }
    let mut domains: Vec<String> = body
        .domains
        .iter()
        .map(|d| d.trim().to_ascii_lowercase())
        .filter(|d| !d.is_empty())
        .collect();
    domains.dedup();
    if domains.len() > 100 {
        return Err("at most 100 domains per certificate".into());
    }
    for d in &domains {
        if !crate::features::sites::vhosts::is_valid_domain(d) {
            return Err(format!("invalid domain: {d}"));
        }
    }
    let challenge_type = body.challenge.trim().to_ascii_lowercase();
    if challenge_type != "http-01" && challenge_type != "dns-01" {
        return Err("challenge must be http-01 or dns-01".into());
    }

    let acct = load_account();
    if acct.email.is_empty() {
        return Err("set an ACME account email first (Settings / TLS)".into());
    }
    let key_path = ensure_account_key()?;
    let (mut acct, mut dir, mut kid, mut nonce) =
        find_or_register_account(&key_path, &acct.email, body.staging)?;

    // newOrder
    let identifiers: Vec<serde_json::Value> = domains
        .iter()
        .map(|d| serde_json::json!({"type":"dns","value":d}))
        .collect();
    let order_payload = serde_json::json!({"identifiers": identifiers});
    let mut r = {
        let new_order_url = dir
            .get("newOrder")
            .and_then(|v| v.as_str())
            .ok_or("directory missing newOrder")?;
        acme_post(
            &key_path,
            &serde_json::json!({}),
            Some(&kid),
            new_order_url,
            &mut nonce,
            Some(&order_payload),
        )?
    };
    if r.status >= 400 && r.body.contains("accountDoesNotExist") {
        // The CA no longer knows our stored account (CA reset/rekey, or a
        // test CA restart): forget the stale kid, re-register, retry once.
        let mut stored = load_account();
        stored.account_url = None;
        let _ = save_account(&stored);
        let (acct2, dir2, kid2, nonce2) =
            find_or_register_account(&key_path, &acct.email, body.staging)?;
        acct = acct2;
        dir = dir2;
        kid = kid2;
        nonce = nonce2;
        let new_order_url = dir
            .get("newOrder")
            .and_then(|v| v.as_str())
            .ok_or("directory missing newOrder")?;
        r = acme_post(
            &key_path,
            &serde_json::json!({}),
            Some(&kid),
            new_order_url,
            &mut nonce,
            Some(&order_payload),
        )?;
    }
    if r.status >= 400 {
        return Err(format!("newOrder failed: HTTP {}: {}", r.status, r.body));
    }
    let order_url = r.location.clone();
    let order: serde_json::Value =
        serde_json::from_str(&r.body).map_err(|e| format!("bad order json: {e}"))?;
    let auth_urls: Vec<String> = order
        .get("authorizations")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if auth_urls.is_empty() {
        return Err("order returned no authorizations".into());
    }

    // figure docroot for http-01 (from site or default)
    let known_sites: Vec<crate::features::sites::vhosts::Site> =
        crate::features::sites::vhosts::load_sites();
    let site_docroot = body
        .site_id
        .as_deref()
        .and_then(|sid| known_sites.iter().find(|s| s.id == sid))
        .or_else(|| {
            known_sites.iter().find(|s| {
                s.domains
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&domains[0]))
            })
        })
        .map(|s| s.docroot.clone());
    let fallback_docroot = site_docroot.clone().unwrap_or_else(|| {
        crate::platform::paths::config_dir()
            .join("acme-webroot")
            .to_string_lossy()
            .into_owned()
    });

    let jwk = rsa_jwk(&key_path)?;
    let thumb = jwk_thumbprint(&jwk)?;
    let mut cleanup_dns: Vec<(String, String)> = Vec::new();
    let mut cleanup_http: Vec<PathBuf> = Vec::new();

    let mut fulfill_result: Result<(), String> = Ok(());
    for auth_url in &auth_urls {
        let r = post_as_get(&key_path, &kid, auth_url, &mut nonce)?;
        if r.status >= 400 {
            fulfill_result = Err(format!("auth fetch failed: HTTP {}: {}", r.status, r.body));
            break;
        }
        let auth: serde_json::Value = serde_json::from_str(&r.body)
            .map_err(|e| e.to_string())
            .unwrap_or_default();
        let domain = auth
            .pointer("/identifier/value")
            .and_then(|v| v.as_str())
            .unwrap_or(&domains[0])
            .to_string();
        let challenges = auth
            .get("challenges")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let chall = challenges
            .iter()
            .find(|c| c.get("type").and_then(|v| v.as_str()) == Some(&challenge_type));
        let Some(chall) = chall else {
            fulfill_result = Err(format!(
                "no {challenge_type} challenge offered for {domain}"
            ));
            break;
        };
        let token = chall
            .get("token")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let chall_url = chall
            .get("url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if token.is_empty() || chall_url.is_empty() {
            fulfill_result = Err("challenge missing token/url".into());
            break;
        }
        let key_auth = format!("{token}.{thumb}");

        if challenge_type == "dns-01" {
            let txt_value = b64url(&sha2::Sha256::digest(key_auth.as_bytes()));
            match cloudflare_create_txt(&domain, &txt_value) {
                Ok(rec_id) => cleanup_dns.push((domain.clone(), rec_id)),
                Err(e) => {
                    fulfill_result = Err(e);
                    break;
                }
            }
        } else {
            // http-01: place token under docroot
            let root = site_docroot
                .clone()
                .unwrap_or_else(|| fallback_docroot.clone());
            match write_http01_token(&root, &token, &key_auth) {
                Ok(p) => cleanup_http.push(p),
                Err(e) => {
                    fulfill_result = Err(e);
                    break;
                }
            }
        }
    }

    // trigger challenges after placing tokens/records
    if fulfill_result.is_ok() {
        if challenge_type == "dns-01" {
            // give DNS a moment to propagate
            std::thread::sleep(std::time::Duration::from_secs(8));
        }
        // re-fetch auths and trigger
        for auth_url in &auth_urls {
            let r = post_as_get(&key_path, &kid, auth_url, &mut nonce);
            if let Ok(r) = r {
                let auth: serde_json::Value = serde_json::from_str(&r.body).unwrap_or_default();
                let challenges = auth
                    .get("challenges")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                if let Some(chall) = challenges
                    .iter()
                    .find(|c| c.get("type").and_then(|v| v.as_str()) == Some(&challenge_type))
                {
                    let chall_url = chall.get("url").and_then(|v| v.as_str()).unwrap_or("");
                    let status = chall.get("status").and_then(|v| v.as_str()).unwrap_or("");
                    if !chall_url.is_empty() && status == "pending" {
                        let _ = acme_post(
                            &key_path,
                            &serde_json::json!({}),
                            Some(&kid),
                            chall_url,
                            &mut nonce,
                            Some(&serde_json::json!({})),
                        );
                    }
                }
            }
        }
        // wait for validations
        for auth_url in &auth_urls {
            if let Err(e) = wait_for_auth_valid(&key_path, &kid, auth_url, &mut nonce) {
                fulfill_result = Err(e);
                break;
            }
        }
    }

    // cleanup challenges (best effort)
    for (domain, rec_id) in &cleanup_dns {
        let _ = cloudflare_delete_txt(domain, rec_id);
    }
    for p in &cleanup_http {
        cleanup_http01_token(p);
    }

    fulfill_result?;

    // finalize
    let order = poll_order_ready(&key_path, &kid, &order_url, &mut nonce)?;
    let finalize_url = order
        .get("finalize")
        .and_then(|v| v.as_str())
        .ok_or("order missing finalize URL")?
        .to_string();
    let tmp = acme_dir().join("tmp");
    let (domain_key_path, csr_b64) = generate_domain_key_and_csr(&domains, &tmp)?;
    let r = acme_post(
        &key_path,
        &serde_json::json!({}),
        Some(&kid),
        &finalize_url,
        &mut nonce,
        Some(&serde_json::json!({"csr": csr_b64})),
    )?;
    if r.status >= 400 && r.status != 200 && r.status != 201 {
        return Err(format!("finalize failed: HTTP {}: {}", r.status, r.body));
    }

    // poll until valid
    let final_order = poll_order_ready(&key_path, &kid, &order_url, &mut nonce)?;
    let cert_url = final_order
        .get("certificate")
        .and_then(|v| v.as_str())
        .ok_or("order valid but no certificate URL")?;
    let r = post_as_get(&key_path, &kid, cert_url, &mut nonce)?;
    if r.status >= 400 {
        return Err(format!(
            "certificate download failed: HTTP {}: {}",
            r.status, r.body
        ));
    }
    let cert_pem = r.body.clone();
    let key_pem = fs::read_to_string(&domain_key_path).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&tmp);

    let cert_name = domains[0].replace('.', "-");
    // Remember a site match for renewals: if not supplied, apply to the site
    // whose domains include the primary domain (if any).
    let resolved_site = body.site_id.clone().or_else(|| {
        let sites: Vec<crate::features::sites::vhosts::Site> =
            crate::features::sites::vhosts::load_sites();
        sites
            .into_iter()
            .find(|s| {
                s.domains
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&domains[0]))
            })
            .map(|s| s.id)
    });
    let entry = store_issued_cert(&cert_name, &domains, &challenge_type, &cert_pem, &key_pem)?;

    let mut applied = None;
    if let Some(sid) = resolved_site.as_deref() {
        match apply_cert_to_site(sid, &entry) {
            Ok(note) => {
                applied = Some(serde_json::json!({"site_id": sid, "ok": true, "note": note}))
            }
            Err(e) => applied = Some(serde_json::json!({"site_id": sid, "ok": false, "error": e})),
        }
    }

    crate::features::observability::activity::record(
        "certs",
        &format!(
            "issued ACME cert for {} ({challenge_type})",
            domains.join(",")
        ),
        "ok",
    );
    Ok(serde_json::json!({
        "ok": true,
        "domains": domains,
        "challenge": challenge_type,
        "cert": entry,
        "applied": applied,
        "account": { "email": acct.email, "directory": acct.directory }
    }))
}

// ---------- handlers ----------

pub async fn get_acme_account() -> Json<serde_json::Value> {
    let acct = load_account();
    let has_key = account_key_path().exists();
    Json(serde_json::json!({
        "configured": !acct.email.is_empty(),
        "email": acct.email,
        "directory": acct.directory,
        "account_url": acct.account_url,
        "has_key": has_key,
        "created_epoch": acct.created_epoch,
    }))
}

pub async fn save_acme_account(Json(body): Json<SaveAccountBody>) -> impl IntoResponse {
    let email = body.email.trim().to_string();
    if email.is_empty() || !email.contains('@') {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({"error":"a valid email is required"})),
        )
            .into_response();
    }
    let dir = acme_directory_url(body.staging);
    let mut acct = load_account();
    acct.email = email;
    acct.directory = dir;
    acct.account_url = None; // force re-register when changed
    acct.created_epoch = now_secs();
    if let Err(e) = save_account(&acct) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({"error":e})),
        )
            .into_response();
    }
    let _ = ensure_account_key();
    crate::features::observability::activity::record("certs", "updated ACME account email", "ok");
    (
        StatusCode::OK,
        Json(serde_json::json!({"ok":true,"email":acct.email,"directory":acct.directory})),
    )
        .into_response()
}

pub async fn issue_acme(Json(body): Json<IssueBody>) -> impl IntoResponse {
    let res = tokio::task::spawn_blocking(move || issue_certificate(body))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(v) => (StatusCode::OK, Json(v)).into_response(),
        Err(e) => {
            crate::features::observability::activity::record(
                "certs",
                &format!("ACME issue failed: {e}"),
                "error",
            );
            let client_err = e.contains("required")
                || e.contains("invalid")
                || e.contains("must be")
                || e.contains("set an ACME account email")
                || e.contains("no ") && e.contains("offered");
            let code = if client_err {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::BAD_GATEWAY
            };
            (code, Json(serde_json::json!({"ok":false,"error":e}))).into_response()
        }
    }
}

// ---------- renewal ----------

#[derive(Deserialize)]
pub struct RenewBody {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub force: bool,
}

/// Renew ACME-issued certificates. With `only_id` the matching cert is
/// renewed regardless of expiry; without it only certs expiring within 30
/// days are renewed (unless `force`).
pub fn renew_due_certs(
    only_id: Option<&str>,
    force: bool,
) -> Result<Vec<serde_json::Value>, String> {
    let account = load_account();
    let entries: Vec<crate::features::edge::certs::CertEntry> = fs::read_to_string(
        crate::platform::paths::config_dir()
            .join("certs")
            .join("index.json"),
    )
    .ok()
    .and_then(|s| serde_json::from_str(&s).ok())
    .unwrap_or_default();
    let now = now_secs();
    let mut targets: Vec<crate::features::edge::certs::CertEntry> = Vec::new();
    if let Some(id) = only_id {
        let Some(entry) = entries.iter().find(|e| e.id == id) else {
            return Err("certificate not found".into());
        };
        if !entry.acme || entry.domains.is_empty() {
            return Err("certificate was not issued by ACME (no domains recorded)".into());
        }
        targets.push(entry.clone());
    } else {
        for e in entries.iter().filter(|e| e.acme && !e.domains.is_empty()) {
            if force || e.expiry_epoch <= now + 30 * 86400 {
                targets.push(e.clone());
            }
        }
    }
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    if account.email.is_empty() {
        return Err("ACME account email not configured".into());
    }
    let staging = account.directory == STAGING_DIRECTORY;
    let mut results = Vec::new();
    for entry in targets {
        let challenge = if !entry.challenge.is_empty() {
            entry.challenge.clone()
        } else if crate::features::edge::tunnel::load_cf_config().is_some() {
            "dns-01".to_string()
        } else {
            "http-01".to_string()
        };
        let res = issue_certificate(IssueBody {
            domains: entry.domains.clone(),
            challenge,
            site_id: None,
            staging,
        });
        match res {
            Ok(v) => {
                // Remove the superseded cert files + index row after the new
                // cert has been stored and applied to its site.
                if let Some(new_id) = v.pointer("/cert/id").and_then(|x| x.as_str()) {
                    if new_id != entry.id {
                        let _ = crate::features::edge::certs::remove_cert_entry(&entry.id);
                    }
                }
                crate::features::observability::activity::record(
                    "certs",
                    &format!("renewed ACME cert for {}", entry.domains.join(",")),
                    "ok",
                );
                results.push(serde_json::json!({
                    "old_id": entry.id,
                    "ok": true,
                    "cert": v.get("cert"),
                    "applied": v.get("applied"),
                }));
            }
            Err(e) => {
                crate::features::observability::activity::record(
                    "certs",
                    &format!("ACME renewal failed for {}: {e}", entry.domains.join(",")),
                    "error",
                );
                results.push(serde_json::json!({ "old_id": entry.id, "ok": false, "error": e }));
            }
        }
    }
    Ok(results)
}

pub async fn renew_acme(Json(body): Json<RenewBody>) -> impl IntoResponse {
    let only = body.id.clone();
    let force = body.force || only.is_some();
    let res = tokio::task::spawn_blocking(move || renew_due_certs(only.as_deref(), force))
        .await
        .unwrap_or_else(|e| Err(e.to_string()));
    match res {
        Ok(results) => {
            let renewed = results
                .iter()
                .filter(|r| r.get("ok").and_then(|v| v.as_bool()) == Some(true))
                .count();
            (
                StatusCode::OK,
                Json(serde_json::json!({ "ok": true, "renewed": renewed, "results": results })),
            )
                .into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct RevokeBody {
    pub id: String,
    #[serde(default)]
    pub reason: u8,
}

/// Revokes an ACME-issued certificate by ID (`WEB-U08`) via RFC 8555 `revokeCert`.
pub async fn revoke_acme(Json(body): Json<RevokeBody>) -> impl IntoResponse {
    let id = body.id.trim().to_string();
    let reason = body.reason;
    let res = tokio::task::spawn_blocking(move || {
        let entries: Vec<crate::features::edge::certs::CertEntry> = fs::read_to_string(
            crate::platform::paths::config_dir()
                .join("certs")
                .join("index.json"),
        )
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
        let entry = entries
            .iter()
            .find(|m| m.id == id && m.acme)
            .ok_or_else(|| format!("no ACME-managed certificate found for id '{id}'"))?;
        let acct = load_account();
        if acct.email.is_empty() {
            return Err("ACME account email not configured".to_string());
        }
        let staging = acct.directory == STAGING_DIRECTORY;
        let key_path = ensure_account_key()?;
        let jwk = rsa_jwk(&key_path)?;
        let (_acct, dir, kid, mut nonce) =
            find_or_register_account(&key_path, &acct.email, staging)?;
        let revoke_url = dir
            .get("revokeCert")
            .and_then(|v| v.as_str())
            .ok_or("ACME directory missing revokeCert URL")?
            .to_string();
        let cert_path = crate::platform::paths::config_dir()
            .join("certs")
            .join(format!("{}.crt", entry.id));
        if !cert_path.exists() {
            return Err(format!(
                "certificate file not found: {}",
                cert_path.display()
            ));
        }
        let cert_out = std::process::Command::new("openssl")
            .args([
                "x509",
                "-in",
                cert_path.to_string_lossy().as_ref(),
                "-outform",
                "DER",
            ])
            .output()
            .map_err(|e| e.to_string())?;
        if !cert_out.status.success() {
            return Err(String::from_utf8_lossy(&cert_out.stderr).trim().to_string());
        }
        let payload = serde_json::json!({
            "certificate": b64url(&cert_out.stdout),
            "reason": reason,
        });
        let resp = acme_post(
            &key_path,
            &jwk,
            Some(&kid),
            &revoke_url,
            &mut nonce,
            Some(&payload),
        )?;
        if resp.status >= 200 && resp.status < 300 {
            crate::features::observability::activity::record(
                "certs",
                &format!("revoked ACME cert {id}"),
                "ok",
            );
            Ok(())
        } else {
            Err(format!(
                "ACME revoke failed (HTTP {}): {}",
                resp.status, resp.body
            ))
        }
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));

    match res {
        Ok(()) => (
            StatusCode::OK,
            Json(serde_json::json!({ "ok": true, "revoked": true })),
        )
            .into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "ok": false, "error": e })),
        )
            .into_response(),
    }
}

/// Background auto-renewer: checks every 12h (override with
/// CARBON_ACME_RENEW_INTERVAL_SECS) and renews ACME certs within 30 days of
/// expiry, then applies the new material to the matching site.
pub fn spawn_renewer() {
    tokio::spawn(async {
        let interval = std::env::var("CARBON_ACME_RENEW_INTERVAL_SECS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|v| *v > 0)
            .unwrap_or(12 * 3600);
        let initial = interval.min(300);
        tokio::time::sleep(std::time::Duration::from_secs(initial)).await;
        loop {
            let res = tokio::task::spawn_blocking(|| renew_due_certs(None, false))
                .await
                .unwrap_or_else(|e| Err(e.to_string()));
            if let Ok(results) = res {
                if !results.is_empty() {
                    let ok = results
                        .iter()
                        .filter(|r| r.get("ok").and_then(|v| v.as_bool()) == Some(true))
                        .count();
                    let state = if ok == results.len() { "ok" } else { "error" };
                    crate::features::observability::activity::record(
                        "certs",
                        &format!("ACME auto-renew: {ok}/{} succeeded", results.len()),
                        state,
                    );
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(interval)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_rfc4648_vectors() {
        assert_eq!(b64url(b""), "");
        assert_eq!(b64url(b"f"), "Zg");
        assert_eq!(b64url(b"fo"), "Zm8");
        assert_eq!(b64url(b"foo"), "Zm9v");
        assert_eq!(b64url(b"foob"), "Zm9vYg");
        assert_eq!(b64url(b"fooba"), "Zm9vYmE");
        assert_eq!(b64url(b"foobar"), "Zm9vYmFy");
        // URL-safe alphabet, no padding
        assert_eq!(b64url(&[0xfb, 0xff, 0xfe]), "-__-");
    }

    #[test]
    fn hex_decode_ignores_colons_and_rejects_odd() {
        assert_eq!(hex_decode("00:ff:10"), Some(vec![0x00, 0xff, 0x10]));
        assert_eq!(hex_decode("AQAB"), None);
        assert_eq!(hex_decode("abc"), None);
        assert_eq!(hex_decode(""), Some(vec![]));
    }

    #[test]
    fn jwk_thumbprint_matches_rfc7638_example() {
        // RFC 7638 Section 3.1 RSA key.
        let jwk = serde_json::json!({
            "kty": "RSA",
            "n": "0vx7agoebGcQSuuPiLJXZptN9nndrQmbXEps2aiAFbWhM78LhWx4cbbfAAtVT86zwu1RK7aPFFxuhDR1L6tSoc_BJECPebWKRXjBZCiFV4n3oknjhMstn64tZ_2W-5JsGY4Hc5n9yBXArwl93lqt7_RN5w6Cf0h4QyQ5v-65YGjQR0_FDW2QvzqY368QQMicAtaSqzs8KJZgnYb9c7d0zgdAZHzu6qMQvRL5hajrn1n91CbOpbISD08qNLyrdkt-bFTWhAI4vMQFh6WeZu0fM4lFd2NcRwr3XPksINHaQ-G_xBniIqbw0Ls1jF44-csFCur-kEgU8awapJzKnqDKgw",
            "e": "AQAB",
            "alg": "RS256",
            "kid": "ignored-by-thumbprint"
        });
        assert_eq!(
            jwk_thumbprint(&jwk).unwrap(),
            "NzbLsXh8uDCcd-6MNwXF4W_7noWXFZAfHkxZsRGC9Xs"
        );
    }

    #[test]
    fn dns01_record_name() {
        assert_eq!(dns01_txt_name("example.com"), "_acme-challenge.example.com");
        assert_eq!(
            dns01_txt_name("www.example.com"),
            "_acme-challenge.www.example.com"
        );
    }

    #[test]
    fn issue_validates_domains_and_challenge_before_network() {
        let mk = |domains: Vec<&str>, challenge: &str| IssueBody {
            domains: domains.into_iter().map(str::to_string).collect(),
            challenge: challenge.to_string(),
            site_id: None,
            staging: true,
        };
        assert!(issue_certificate(mk(vec![], "http-01"))
            .unwrap_err()
            .contains("at least one domain"));
        assert!(issue_certificate(mk(vec!["bad_domain"], "http-01"))
            .unwrap_err()
            .contains("invalid domain"));
        assert!(issue_certificate(mk(vec!["example.com"], "tls-alpn-01"))
            .unwrap_err()
            .contains("challenge must be"));
        assert_eq!(default_challenge(), "http-01");
    }

    #[test]
    fn renew_unknown_or_non_acme_id_errors() {
        // Only asserts the control flow; fs paths resolve under the test config dir
        // (a missing index simply yields no entries).
        let e = renew_due_certs(Some("does-not-exist"), true).unwrap_err();
        assert!(e.contains("not found"), "unexpected: {e}");
    }

    #[test]
    fn rsa_jwk_and_rs256_signature_verify_with_openssl() {
        if Command::new("openssl").arg("version").output().is_err() {
            return; // openssl CLI not available in this environment
        }
        let dir = std::env::temp_dir().join(format!("carbon-acme-jwk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let key = dir.join("k.pem");
        run(
            "openssl",
            &["genrsa", "-out", &key.to_string_lossy(), "2048"],
            None,
        )
        .unwrap();

        let jwk = rsa_jwk(&key).unwrap();
        assert_eq!(jwk["kty"], "RSA");
        assert_eq!(jwk["e"], "AQAB");
        let n = jwk["n"].as_str().unwrap();
        assert!(
            n.len() > 300 && !n.contains('=') && !n.contains('+') && !n.contains('/'),
            "n={n}"
        );

        // Signing input -> RS256 signature -> verify with the public half.
        let sig = sign_rs256(&key, b"protected.payload").unwrap();
        assert_eq!(sig.len(), 256, "2048-bit RSA signature should be 256 bytes");
        let pubkey = dir.join("pub.pem");
        run(
            "openssl",
            &[
                "rsa",
                "-in",
                &key.to_string_lossy(),
                "-pubout",
                "-out",
                &pubkey.to_string_lossy(),
            ],
            None,
        )
        .unwrap();
        let msg = dir.join("msg.txt");
        fs::write(&msg, b"protected.payload").unwrap();
        let sigf = dir.join("sig.bin");
        fs::write(&sigf, &sig).unwrap();
        let verified = run(
            "openssl",
            &[
                "dgst",
                "-sha256",
                "-verify",
                &pubkey.to_string_lossy(),
                "-signature",
                &sigf.to_string_lossy(),
                &msg.to_string_lossy(),
            ],
            None,
        )
        .unwrap();
        assert!(verified.contains("Verified OK"), "openssl said: {verified}");

        // Tampered message must fail verification.
        fs::write(&msg, b"protected.payloaX").unwrap();
        assert!(run(
            "openssl",
            &[
                "dgst",
                "-sha256",
                "-verify",
                &pubkey.to_string_lossy(),
                "-signature",
                &sigf.to_string_lossy(),
                &msg.to_string_lossy(),
            ],
            None
        )
        .is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn csr_generation_includes_all_dns_sans() {
        if Command::new("openssl").arg("version").output().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("carbon-acme-csr-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let domains = vec!["example.com".to_string(), "www.example.com".to_string()];
        let (key_path, csr_b64) = generate_domain_key_and_csr(&domains, &dir).unwrap();
        assert!(key_path.exists());
        assert!(
            !csr_b64.contains('=') && !csr_b64.contains('+') && !csr_b64.contains('/'),
            "csr should be base64url"
        );
        // Decode DER and inspect the embedded CN/SAN text via `openssl req -inform DER`.
        let der = {
            // base64url -> bytes for inspection
            let mut out = Vec::new();
            let mut acc: u32 = 0;
            let mut bits = 0;
            for b in csr_b64.bytes() {
                let v = match b {
                    b'A'..=b'Z' => b - b'A',
                    b'a'..=b'z' => b - b'a' + 26,
                    b'0'..=b'9' => b - b'0' + 52,
                    b'-' => 62,
                    b'_' => 63,
                    _ => panic!("non-urlsafe char in csr"),
                } as u32;
                acc = (acc << 6) | v;
                bits += 6;
                if bits >= 8 {
                    bits -= 8;
                    out.push(((acc >> bits) & 0xff) as u8);
                }
            }
            out
        };
        let der_path = dir.join("req.der");
        fs::write(&der_path, &der).unwrap();
        // Some Windows OpenSSL builds have no usable baked-in default config,
        // so hand `req` a minimal one when asking it to pretty-print.
        let inspect_cfg = dir.join("inspect.cnf");
        fs::write(&inspect_cfg, "[req]\ndistinguished_name=dn\n[dn]\n").unwrap();
        let text = run(
            "openssl",
            &[
                "req",
                "-inform",
                "DER",
                "-in",
                &der_path.to_string_lossy(),
                "-noout",
                "-text",
                "-config",
                &inspect_cfg.to_string_lossy(),
            ],
            None,
        )
        .unwrap();
        assert!(
            text.contains("CN = example.com") || text.contains("CN=example.com"),
            "csr text: {text}"
        );
        assert!(text.contains("DNS:example.com"), "csr text: {text}");
        assert!(text.contains("DNS:www.example.com"), "csr text: {text}");
        assert!(fs::metadata(&key_path).unwrap().len() > 1000);
        let _ = fs::remove_dir_all(&dir);
    }
}
