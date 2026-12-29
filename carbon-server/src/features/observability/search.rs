//! Fast, zero-shell-out global search (`DASH-03`) backing the `Ctrl+K` palette.
//!
//! Searches panel-managed resources stored on disk: Nginx sites, deploy
//! pipelines, cron jobs, and backup archives.

use axum::{extract::Query, response::IntoResponse, Json};
use serde::{Deserialize, Serialize};
use std::fs;

#[derive(Deserialize)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: String,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SearchHit {
    pub kind: &'static str,
    pub label: String,
    pub detail: String,
    pub page: &'static str,
}

fn json_array_from_file(name: &str) -> Vec<serde_json::Value> {
    let path = crate::platform::paths::config_file(name);
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<serde_json::Value>>(&s).ok())
        .unwrap_or_default()
}

pub fn search_hits(query: &str, max_hits: usize) -> Vec<SearchHit> {
    // Bound the work a single keystroke search can cause.
    let q: String = query
        .trim()
        .chars()
        .take(256)
        .collect::<String>()
        .to_ascii_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let mut hits = Vec::new();

    for s in json_array_from_file("sites.json") {
        let name = s.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let domains = s
            .get("domains")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_default();
        if name.to_ascii_lowercase().contains(&q) || domains.to_ascii_lowercase().contains(&q) {
            hits.push(SearchHit {
                kind: "site",
                label: if domains.is_empty() {
                    name.to_string()
                } else {
                    domains
                },
                detail: name.to_string(),
                page: "sites",
            });
        }
    }

    for d in json_array_from_file("deploys.json") {
        let name = d.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let repo = d.get("repo_url").and_then(|v| v.as_str()).unwrap_or("");
        let domain = d.get("domain").and_then(|v| v.as_str()).unwrap_or("");
        if name.to_ascii_lowercase().contains(&q)
            || repo.to_ascii_lowercase().contains(&q)
            || domain.to_ascii_lowercase().contains(&q)
        {
            hits.push(SearchHit {
                kind: "deploy",
                label: name.to_string(),
                detail: if domain.is_empty() { repo } else { domain }.to_string(),
                page: "deploys",
            });
        }
    }

    for c in json_array_from_file("crons.json") {
        let name = c.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let cmd = c.get("command").and_then(|v| v.as_str()).unwrap_or("");
        if name.to_ascii_lowercase().contains(&q) || cmd.to_ascii_lowercase().contains(&q) {
            hits.push(SearchHit {
                kind: "cron",
                label: name.to_string(),
                detail: cmd.chars().take(60).collect(),
                page: "cron",
            });
        }
    }

    if let Ok(entries) = fs::read_dir(crate::platform::paths::backup_dir()) {
        for e in entries.flatten() {
            let fname = e.file_name().to_string_lossy().into_owned();
            if fname.to_ascii_lowercase().contains(&q) {
                hits.push(SearchHit {
                    kind: "backup",
                    label: fname,
                    detail: "backup archive".to_string(),
                    page: "backups",
                });
            }
        }
    }

    hits.truncate(max_hits);
    hits
}

/// `GET /api/search?q=<query>` — global search across panel resources.
pub async fn global_search(Query(q): Query<SearchQuery>) -> impl IntoResponse {
    Json(serde_json::json!({
        "query": q.q,
        "hits": search_hits(&q.q, 20),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_query_returns_no_hits() {
        assert!(search_hits("", 10).is_empty());
        assert!(search_hits("   ", 10).is_empty());
    }
}
