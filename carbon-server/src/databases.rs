use axum::Json;
use serde::Serialize;

#[derive(Serialize)]
pub struct DatabaseInstance {
    pub id: String,
    pub name: String,
    pub engine: &'static str,
    pub image: String,
    pub state: String,
    pub port: String,
    pub conn_template: String,
}

fn detect_engine(image: &str) -> Option<(&'static str, &'static str)> {
    let low = image.to_ascii_lowercase();
    if low.contains("postgres") {
        Some(("PostgreSQL", "postgresql://postgres:<password>@127.0.0.1:{port}/postgres"))
    } else if low.contains("mariadb") {
        Some(("MariaDB", "mysql://root:<password>@127.0.0.1:{port}/db"))
    } else if low.contains("mysql") {
        Some(("MySQL", "mysql://root:<password>@127.0.0.1:{port}/db"))
    } else if low.contains("redis") || low.contains("valkey") {
        Some(("Redis", "redis://127.0.0.1:{port}"))
    } else if low.contains("mongo") {
        Some(("MongoDB", "mongodb://127.0.0.1:{port}"))
    } else if low.contains("sqlite-web") {
        Some(("SQLite Web", "http://127.0.0.1:{port}"))
    } else {
        None
    }
}

pub async fn list_databases() -> Json<Vec<DatabaseInstance>> {
    let Ok((code, raw)) = crate::docker::docker_http_raw("GET", "/containers/json?all=1").await else {
        return Json(Vec::new());
    };
    if code >= 400 {
        return Json(Vec::new());
    }
    let containers: Vec<serde_json::Value> = serde_json::from_str(&raw).unwrap_or_default();
    let mut dbs = Vec::new();
    for ct in containers {
        let image = ct.get("Image").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let Some((engine, tmpl)) = detect_engine(&image) else { continue };
        let id: String = ct.get("Id").and_then(|x| x.as_str()).unwrap_or("").chars().take(12).collect();
        let name = ct
            .pointer("/Names/0")
            .and_then(|x| x.as_str())
            .unwrap_or(&id)
            .trim_start_matches('/')
            .to_string();
        let state = ct.get("State").and_then(|x| x.as_str()).unwrap_or("").to_string();
        let port = ct
            .get("Ports")
            .and_then(|x| x.as_array())
            .and_then(|arr| arr.iter().find_map(|p| p.get("PublicPort").and_then(|n| n.as_u64())))
            .map(|n| n.to_string())
            .unwrap_or_default();
        let conn_template = if port.is_empty() {
            "Not published to host".to_string()
        } else {
            tmpl.replace("{port}", &port)
        };
        dbs.push(DatabaseInstance {
            id,
            name,
            engine,
            image,
            state,
            port,
            conn_template,
        });
    }
    Json(dbs)
}
