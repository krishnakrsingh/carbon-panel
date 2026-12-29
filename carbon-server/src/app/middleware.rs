//! Cross-cutting HTTP middleware (security headers on every response).

use axum::{
    body::Body,
    extract::Request,
    http::{header, HeaderValue},
    middleware,
    response::Response,
};
use std::net::SocketAddr;

use crate::features::identity::auth;

/// Security headers on every response. CSP allows the self-hosted bundle,
/// vendored xterm, inline style attributes (React), and the Google Fonts
/// stylesheet the index page references; everything else is same-origin.
pub async fn security_headers(req: Request<Body>, next: middleware::Next) -> Response {
    let peer = req
        .extensions()
        .get::<axum::extract::ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip());
    let secure = auth::request_is_secure(req.headers(), peer);
    let mut resp = next.run(req).await;
    let headers = resp.headers_mut();
    let set = |headers: &mut axum::http::HeaderMap, name: &'static str, value: &'static str| {
        if let Ok(v) = HeaderValue::from_str(value) {
            headers.insert(name, v);
        }
    };
    set(
        headers,
        header::CONTENT_SECURITY_POLICY.as_str(),
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline' https://fonts.googleapis.com; \
         font-src 'self' data: https://fonts.gstatic.com; img-src 'self' data: blob:; \
         connect-src 'self' ws: wss:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'",
    );
    set(headers, header::X_CONTENT_TYPE_OPTIONS.as_str(), "nosniff");
    set(headers, header::REFERRER_POLICY.as_str(), "no-referrer");
    set(headers, "x-frame-options", "DENY");
    set(
        headers,
        "permissions-policy",
        "camera=(), microphone=(), geolocation=()",
    );
    if secure {
        set(
            headers,
            header::STRICT_TRANSPORT_SECURITY.as_str(),
            "max-age=63072000; includeSubDomains",
        );
    }
    resp
}
