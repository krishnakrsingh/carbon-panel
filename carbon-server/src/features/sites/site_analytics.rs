//! Site access/error log analytics (`WEB-04`) — pure-Rust streaming parser
//! over Nginx combined logs (free equivalent of aaPanel Pro Website Statistics).

use axum::{extract::Path as AxumPath, http::StatusCode, response::IntoResponse, Json};
use serde::Serialize;
use std::{collections::HashMap, fs, net::IpAddr};

#[derive(Serialize)]
pub struct SiteAnalytics {
    pub requests: usize,
    pub bytes_sent: u64,
    pub status_2xx: usize,
    pub status_3xx: usize,
    pub status_4xx: usize,
    pub status_5xx: usize,
    pub bot_requests: usize,
    pub top_paths: Vec<(String, usize)>,
    pub top_ips: Vec<(String, usize)>,
}

/// Pure combined-log parser.
pub fn analyze_access_log(text: &str) -> SiteAnalytics {
    let mut requests = 0usize;
    let mut bytes_sent = 0u64;
    let (mut s2, mut s3, mut s4, mut s5, mut bots) = (0, 0, 0, 0, 0);
    let mut paths: HashMap<String, usize> = HashMap::new();
    let mut ips: HashMap<String, usize> = HashMap::new();

    for line in text.lines() {
        let ip = line.split_whitespace().next().unwrap_or("");
        if ip.parse::<IpAddr>().is_err() {
            continue;
        }
        let Some(q1) = line.find('"') else { continue };
        let Some(q2_rel) = line[q1 + 1..].find('"') else {
            continue;
        };
        let req = &line[q1 + 1..q1 + 1 + q2_rel];
        let after = line[q1 + 1 + q2_rel + 1..].trim_start();
        let mut ap = after.split_whitespace();
        let status: u16 = ap.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let bytes: u64 = ap.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        requests += 1;
        bytes_sent = bytes_sent.saturating_add(bytes);
        match status {
            200..=299 => s2 += 1,
            300..=399 => s3 += 1,
            400..=499 => s4 += 1,
            500..=599 => s5 += 1,
            _ => {}
        }
        let path = req
            .split_whitespace()
            .nth(1)
            .unwrap_or("/")
            .split('?')
            .next()
            .unwrap_or("/")
            .to_string();
        *paths.entry(path).or_insert(0) += 1;
        *ips.entry(ip.to_string()).or_insert(0) += 1;
        let low = line.to_ascii_lowercase();
        if low.contains("bot")
            || low.contains("crawl")
            || low.contains("spider")
            || low.contains("curl")
        {
            bots += 1;
        }
    }
    let mut top_paths: Vec<(String, usize)> = paths.into_iter().collect();
    top_paths.sort_by_key(|a| std::cmp::Reverse(a.1));
    top_paths.truncate(10);
    let mut top_ips: Vec<(String, usize)> = ips.into_iter().collect();
    top_ips.sort_by_key(|a| std::cmp::Reverse(a.1));
    top_ips.truncate(10);

    SiteAnalytics {
        requests,
        bytes_sent,
        status_2xx: s2,
        status_3xx: s3,
        status_4xx: s4,
        status_5xx: s5,
        bot_requests: bots,
        top_paths,
        top_ips,
    }
}

pub async fn get_site_analytics(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !crate::features::sites::vhosts::is_valid_site_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid site name" })),
        )
            .into_response();
    }
    let access_path = format!("/var/log/nginx/carbon-{name}.access.log");
    let content = fs::read_to_string(&access_path).unwrap_or_default();
    let start = content.len().saturating_sub(1024 * 1024);
    let analytics = analyze_access_log(&content[start..]);
    Json(serde_json::json!({ "site": name, "analytics": analytics })).into_response()
}

pub async fn get_site_logs(AxumPath(name): AxumPath<String>) -> impl IntoResponse {
    if !crate::features::sites::vhosts::is_valid_site_name(&name) {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "error": "invalid site name" })),
        )
            .into_response();
    }
    let tail_file = |p: String| -> Vec<String> {
        fs::read_to_string(p)
            .unwrap_or_default()
            .lines()
            .rev()
            .take(150)
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect()
    };
    Json(serde_json::json!({
        "site": name,
        "access": tail_file(format!("/var/log/nginx/carbon-{name}.access.log")),
        "error": tail_file(format!("/var/log/nginx/carbon-{name}.error.log")),
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_combined_nginx_log() {
        let log = "198.51.100.1 - - [25/Dec/2026:01:00:00 +0000] \"GET /index.html HTTP/1.1\" 200 1024 \"-\" \"Mozilla/5.0\"\n\
                   198.51.100.1 - - [25/Dec/2026:01:00:01 +0000] \"GET /api/data?a=1 HTTP/1.1\" 200 512 \"-\" \"curl/8.0\"\n\
                   203.0.113.9 - - [25/Dec/2026:01:00:02 +0000] \"GET /missing HTTP/1.1\" 404 128 \"-\" \"Googlebot\"\n";
        let a = analyze_access_log(log);
        assert_eq!(a.requests, 3);
        assert_eq!(a.bytes_sent, 1664);
        assert_eq!(a.status_2xx, 2);
        assert_eq!(a.status_4xx, 1);
        assert_eq!(a.bot_requests, 2);
    }
}
