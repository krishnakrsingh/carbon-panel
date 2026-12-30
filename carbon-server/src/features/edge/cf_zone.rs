//! Expanded Cloudflare Zone controls: zone summary, idempotent DNS record
//! upsert, SSL/TLS mode switching, and cache purge.
//!
//! Reuses the existing `CloudflareConfig` from [`super::tunnel`] and the
//! shared stdin-configured `curl` JSON helper in [`crate::core::exec`] so no
//! new credentials or `Command::new` call sites are introduced.

use axum::{http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::{json, Value};

use super::tunnel::{cf_permission_hint, load_cf_config, CloudflareConfig};
use crate::core::error::CarbonError;
use crate::core::exec::{http_json_request, redact_secret};
use crate::features::observability::activity;

fn cf_api_base() -> String {
    std::env::var("CARBON_CLOUDFLARE_API_BASE")
        .ok()
        .map(|v| v.trim().trim_end_matches('/').to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| "https://api.cloudflare.com/client/v4".to_string())
}

async fn cf_json(
    cfg: &CloudflareConfig,
    method: &str,
    path: &str,
    body: Option<&Value>,
) -> Result<Value, String> {
    let url = format!("{}{path}", cf_api_base());
    let auth = format!("Bearer {}", cfg.api_token);
    let headers = [("Authorization", auth.as_str())];
    let (code, val) = http_json_request(method, &url, &headers, body, 15)
        .await
        .map_err(|e| redact_secret(&e, &cfg.api_token))?;
    if code >= 400 {
        return Err(redact_secret(
            &format!("Cloudflare HTTP {code}: {val}"),
            &cfg.api_token,
        ));
    }
    Ok(val)
}

fn require_cf() -> Result<CloudflareConfig, String> {
    load_cf_config()
        .filter(|c| !c.api_token.is_empty() && !c.zone_id.is_empty())
        .ok_or_else(|| {
            "Cloudflare is not configured yet (connect in Domains & Tunnels)".to_string()
        })
}

pub fn valid_ssl_mode(mode: &str) -> bool {
    matches!(mode, "off" | "flexible" | "full" | "strict")
}

pub fn valid_dns_type(rtype: &str) -> bool {
    matches!(rtype, "A" | "AAAA" | "CNAME" | "TXT" | "MX")
}

/// True when `domain` matches the connected Cloudflare zone (apex or subdomain).
pub fn domain_in_zone(domain: &str, zone_name: &str) -> bool {
    let d = domain.trim().trim_end_matches('.').to_ascii_lowercase();
    let z = zone_name.trim().trim_end_matches('.').to_ascii_lowercase();
    !d.is_empty() && !z.is_empty() && (d == z || d.ends_with(&format!(".{z}")))
}

/// Zone metadata summary (status, nameservers, SSL/TLS mode, DNS count).
pub async fn get_zone_summary() -> Result<Value, String> {
    let cfg = require_cf()?;
    let zone = cf_json(&cfg, "GET", &format!("/zones/{}", cfg.zone_id), None)
        .await
        .map_err(|e| cf_permission_hint(&e))?;
    let ssl_res = cf_json(
        &cfg,
        "GET",
        &format!("/zones/{}/settings/ssl", cfg.zone_id),
        None,
    )
    .await
    .ok();
    let dns_res = cf_json(
        &cfg,
        "GET",
        &format!("/zones/{}/dns_records?per_page=100", cfg.zone_id),
        None,
    )
    .await
    .ok();
    let dns_count = dns_res
        .as_ref()
        .and_then(|v| v.get("result"))
        .and_then(|r| r.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    Ok(json!({
        "configured": true,
        "zone_id": cfg.zone_id,
        "zone_name": cfg.zone_name,
        "account_id": cfg.account_id,
        "tunnel_id": cfg.tunnel_id,
        "status": zone.pointer("/result/status").and_then(|v| v.as_str()).unwrap_or("unknown"),
        "name_servers": zone.pointer("/result/name_servers").cloned().unwrap_or_else(|| json!([])),
        "ssl_mode": ssl_res.as_ref().and_then(|v| v.pointer("/result/value")).cloned().unwrap_or(Value::Null),
        "dns_record_count": dns_count,
    }))
}

pub async fn list_dns_records_data() -> Result<Vec<Value>, String> {
    let cfg = require_cf()?;
    let val = cf_json(
        &cfg,
        "GET",
        &format!("/zones/{}/dns_records?per_page=100", cfg.zone_id),
        None,
    )
    .await
    .map_err(|e| cf_permission_hint(&e))?;
    Ok(val
        .get("result")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default())
}

/// Idempotently create or update a DNS record matching `(rtype, name)`.
/// Returns `(record_id, created_bool, record_json)`.
pub async fn upsert_dns_record(
    rtype: &str,
    name: &str,
    content: &str,
    proxied: bool,
    ttl: u32,
) -> Result<(String, bool, Value), String> {
    let cfg = require_cf()?;
    let rt = rtype.trim().to_ascii_uppercase();
    if !valid_dns_type(&rt) {
        return Err("type must be A, AAAA, CNAME, TXT, or MX".to_string());
    }
    let clean_name = name.trim().trim_end_matches('.').to_ascii_lowercase();
    let clean_content = content.trim();
    if clean_name.is_empty() || clean_content.is_empty() {
        return Err("name and content are required".to_string());
    }

    let mut payload = json!({
        "type": rt,
        "name": clean_name,
        "content": clean_content,
        "ttl": if ttl == 0 { 1 } else { ttl },
    });
    if matches!(rt.as_str(), "A" | "AAAA" | "CNAME") {
        payload["proxied"] = json!(proxied);
    }

    let existing = list_dns_records_data().await.unwrap_or_default();
    let matched = existing.into_iter().find(|rec| {
        rec.get("type")
            .and_then(|v| v.as_str())
            .is_some_and(|t| t.eq_ignore_ascii_case(&rt))
            && rec
                .get("name")
                .and_then(|v| v.as_str())
                .is_some_and(|n| n.trim_end_matches('.').eq_ignore_ascii_case(&clean_name))
    });

    if let Some(rec) = matched {
        let id = rec
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let res = cf_json(
            &cfg,
            "PUT",
            &format!("/zones/{}/dns_records/{id}", cfg.zone_id),
            Some(&payload),
        )
        .await
        .map_err(|e| cf_permission_hint(&e))?;
        let record = res.get("result").cloned().unwrap_or(payload);
        Ok((id, false, record))
    } else {
        let res = cf_json(
            &cfg,
            "POST",
            &format!("/zones/{}/dns_records", cfg.zone_id),
            Some(&payload),
        )
        .await
        .map_err(|e| cf_permission_hint(&e))?;
        let record = res.get("result").cloned().unwrap_or(payload);
        let id = record
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        Ok((id, true, record))
    }
}

pub async fn delete_dns_record_data(id: &str) -> Result<(), String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("invalid DNS record id".to_string());
    }
    let cfg = require_cf()?;
    cf_json(
        &cfg,
        "DELETE",
        &format!("/zones/{}/dns_records/{id}", cfg.zone_id),
        None,
    )
    .await
    .map_err(|e| cf_permission_hint(&e))?;
    Ok(())
}

pub async fn set_ssl_mode(mode: &str) -> Result<Value, String> {
    let m = mode.trim().to_ascii_lowercase();
    if !valid_ssl_mode(&m) {
        return Err("ssl_mode must be off, flexible, full, or strict".to_string());
    }
    let cfg = require_cf()?;
    let payload = json!({ "value": m });
    let res = cf_json(
        &cfg,
        "PATCH",
        &format!("/zones/{}/settings/ssl", cfg.zone_id),
        Some(&payload),
    )
    .await
    .map_err(|e| cf_permission_hint(&e))?;
    Ok(json!({
        "ok": true,
        "ssl_mode": res.pointer("/result/value").and_then(|v| v.as_str()).unwrap_or(&m),
    }))
}

pub async fn purge_cache(files: Option<Vec<String>>) -> Result<Value, String> {
    let cfg = require_cf()?;
    let payload = match files.filter(|f| !f.is_empty()) {
        Some(list) => json!({ "files": list }),
        None => json!({ "purge_everything": true }),
    };
    cf_json(
        &cfg,
        "POST",
        &format!("/zones/{}/purge_cache", cfg.zone_id),
        Some(&payload),
    )
    .await
    .map_err(|e| cf_permission_hint(&e))?;
    Ok(json!({ "ok": true, "zone_name": cfg.zone_name }))
}

// ---------- REST Handlers ----------

pub async fn get_zone_handler() -> impl IntoResponse {
    match get_zone_summary().await {
        Ok(v) => Json(v).into_response(),
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct UpsertDnsBody {
    pub rtype: String,
    pub name: String,
    pub content: String,
    #[serde(default = "default_proxied")]
    pub proxied: bool,
    #[serde(default = "default_ttl")]
    pub ttl: u32,
}

fn default_proxied() -> bool {
    true
}
fn default_ttl() -> u32 {
    1
}

pub async fn upsert_dns_handler(Json(body): Json<UpsertDnsBody>) -> impl IntoResponse {
    match upsert_dns_record(
        &body.rtype,
        &body.name,
        &body.content,
        body.proxied,
        body.ttl,
    )
    .await
    {
        Ok((id, created, record)) => {
            activity::record(
                "cf.dns.upsert",
                &format!(
                    "{} DNS {} {}",
                    if created { "created" } else { "updated" },
                    body.rtype,
                    body.name
                ),
                "ok",
            );
            (
                if created {
                    StatusCode::CREATED
                } else {
                    StatusCode::OK
                },
                Json(json!({ "ok": true, "id": id, "created": created, "record": record })),
            )
                .into_response()
        }
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct SslModeBody {
    pub mode: String,
}

pub async fn set_ssl_mode_handler(Json(body): Json<SslModeBody>) -> impl IntoResponse {
    match set_ssl_mode(&body.mode).await {
        Ok(v) => {
            activity::record(
                "cf.ssl_mode",
                &format!("set Cloudflare SSL mode to {}", body.mode),
                "ok",
            );
            Json(v).into_response()
        }
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct PurgeCacheBody {
    #[serde(default)]
    pub files: Option<Vec<String>>,
}

pub async fn purge_cache_handler(Json(body): Json<PurgeCacheBody>) -> impl IntoResponse {
    match purge_cache(body.files).await {
        Ok(v) => {
            activity::record("cf.cache.purge", "purged Cloudflare zone cache", "ok");
            Json(v).into_response()
        }
        Err(e) => CarbonError::bad_gateway(e).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zone_and_ssl_validation() {
        assert!(domain_in_zone("myapp.com", "myapp.com"));
        assert!(domain_in_zone("api.myapp.com", "myapp.com"));
        assert!(!domain_in_zone("evilmyapp.com", "myapp.com"));
        assert!(!domain_in_zone("other.org", "myapp.com"));
        assert!(valid_ssl_mode("strict"));
        assert!(valid_ssl_mode("full"));
        assert!(!valid_ssl_mode("broken"));
    }
}
