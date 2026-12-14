//! Static UI assets and shared response headers.

use axum::body::Body;
use axum::extract::Request;
use axum::http::header;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response as ApiResponse};

const INDEX: &str = include_str!("../static/index.html");
const APP_JS: &str = include_str!("../static/app.js");
const STYLES: &str = include_str!("../static/styles.css");

fn asset(content_type: &'static str, body: &'static str) -> ApiResponse {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-store"),
        ],
        Body::from(body),
    )
        .into_response()
}

pub async fn index() -> ApiResponse {
    asset("text/html; charset=utf-8", INDEX)
}

pub async fn app_js() -> ApiResponse {
    asset("text/javascript; charset=utf-8", APP_JS)
}

pub async fn styles() -> ApiResponse {
    asset("text/css; charset=utf-8", STYLES)
}

/// Add security headers to every response without touching route bodies.
pub async fn security_headers(request: Request, next: Next) -> ApiResponse {
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        header::HeaderValue::from_static(
            "default-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
        ),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        header::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        header::HeaderValue::from_static("no-referrer"),
    );
    response
}
