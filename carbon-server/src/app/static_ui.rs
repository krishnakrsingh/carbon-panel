use axum::{
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../carbon-ui/dist"]
struct Assets;

pub async fn static_handler(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    // Never answer unknown API/MCP/WebSocket paths with the SPA shell:
    // clients would try to parse index.html as JSON and hide the real 404.
    if path == "api"
        || path.starts_with("api/")
        || path == "mcp"
        || path.starts_with("mcp/")
        || path.starts_with("ws/")
    {
        return (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "application/json")],
            r#"{"error":"endpoint not found"}"#,
        )
            .into_response();
    }
    if !path.is_empty() {
        if let Some(content) = Assets::get(path) {
            let mime = mime_guess::from_path(path).first_or_octet_stream();
            // Vite emits content-hashed bundles under `assets/`, so they can
            // be cached immutably. Unhashed public files (sw.js, manifest,
            // logos, vendor scripts) revalidate on each load.
            let cache_control = if path.starts_with("assets/") {
                "public, max-age=31536000, immutable"
            } else {
                "no-cache, must-revalidate"
            };
            return (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, mime.as_ref().to_string()),
                    (header::CACHE_CONTROL, cache_control.to_string()),
                ],
                content.data.into_owned(),
            )
                .into_response();
        }
    }
    match Assets::get("index.html") {
        Some(index) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
                (
                    header::CACHE_CONTROL,
                    "no-store, must-revalidate".to_string(),
                ),
            ],
            index.data.into_owned(),
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, "UI bundle missing").into_response(),
    }
}
