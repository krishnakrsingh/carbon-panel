use serde::{Deserialize, Serialize};
use sha2::Digest;
#[cfg(test)]
use std::process::Command;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub(super) static ACME_LOCK: Mutex<()> = Mutex::new(());

pub(super) const DEFAULT_DIRECTORY: &str = "https://acme-v02.api.letsencrypt.org/directory";
pub(super) const STAGING_DIRECTORY: &str = "https://acme-staging-v02.api.letsencrypt.org/directory";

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

/// Contact address used when the operator never configured an ACME email.
/// Zero-touch agent flows (`launch_app` with TLS) must not fail just because
/// the Settings/TLS email field is empty; the operator can replace it later.
pub(super) fn default_account_email(domain: &str) -> String {
    format!("admin@{}", domain.trim().to_ascii_lowercase())
}

use crate::core::time::now_secs;
pub(super) fn acme_dir() -> PathBuf {
    crate::platform::paths::config_dir().join("acme")
}
pub(super) fn account_key_path() -> PathBuf {
    acme_dir().join("account.key")
}
pub(super) fn account_json_path() -> PathBuf {
    acme_dir().join("account.json")
}

pub(super) fn ensure_acme_dir() -> Result<(), String> {
    fs::create_dir_all(acme_dir()).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(acme_dir(), fs::Permissions::from_mode(0o700));
    }
    Ok(())
}

pub(super) fn load_account() -> AcmeAccount {
    fs::read_to_string(account_json_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
pub(super) fn save_account(a: &AcmeAccount) -> Result<(), String> {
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
pub(super) fn set_private(p: &Path) {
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

#[cfg(test)]
use super::acme_handlers::renew_due_certs;
pub use super::acme_handlers::{
    get_acme_account, issue_acme, renew_acme, revoke_acme, save_acme_account, spawn_renewer,
};
use super::acme_proto::{
    acme_post, b64url, ensure_account_key, find_or_register_account, jwk_thumbprint, post_as_get,
    rsa_jwk, run,
};
#[cfg(test)]
use super::acme_proto::{hex_decode, sign_rs256};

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

fn write_http01_token(token: &str, key_auth: &str) -> Result<PathBuf, String> {
    let base = crate::platform::paths::acme_webroot_dir();
    let well_known = base.join(".well-known");
    let dir = well_known.join("acme-challenge");
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create challenge dir: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // nginx workers run as an unprivileged user; make the challenge tree
        // traversable/readable even when the panel itself runs as root with a
        // restrictive umask or a 0700 data directory.
        for p in [
            base.parent(),
            Some(base.as_path()),
            Some(well_known.as_path()),
            Some(dir.as_path()),
        ]
        .into_iter()
        .flatten()
        {
            let _ = fs::set_permissions(p, fs::Permissions::from_mode(0o755));
        }
    }
    let p = dir.join(token);
    fs::write(&p, key_auth).map_err(|e| format!("cannot write challenge token: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o644));
    }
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

    let mut acct = load_account();
    if acct.email.trim().is_empty() {
        // Auto-provision a contact from the primary domain so the agent
        // golden path (launch_app -> TLS) is zero-touch. The account key and
        // registration persist; a real email can be set in Settings/TLS.
        acct.email = default_account_email(&domains[0]);
        save_account(&acct)?;
        crate::features::observability::activity::record(
            "acme.account",
            &format!("auto-provisioned ACME contact {}", acct.email),
            "ok",
        );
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

    // HTTP-01 tokens are written to the dedicated nginx-readable ACME
    // webroot (see `paths::acme_webroot_dir`), not the site docroot: the
    // panel data dir may be under /root with mode 0700, which nginx workers
    // cannot traverse. Site lookup is only needed later to attach the cert.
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
            // http-01: place token in the dedicated challenge webroot.
            match write_http01_token(&token, &key_auth) {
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
    fn default_account_email_derived_from_primary_domain() {
        assert_eq!(default_account_email("  Example.COM "), "admin@example.com");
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
