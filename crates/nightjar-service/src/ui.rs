//! Static UI assets and shared response headers.

use axum::body::Body;
use axum::extract::{OriginalUri, Request};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response as ApiResponse};

include!(concat!(env!("OUT_DIR"), "/frontend.rs"));

fn asset(content_type: &'static str, cache: &'static str, body: &'static [u8]) -> ApiResponse {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, cache),
        ],
        Body::from(body),
    )
        .into_response()
}

pub async fn index() -> ApiResponse {
    asset("text/html; charset=utf-8", "no-store", INDEX)
}

pub async fn hashed_asset(OriginalUri(uri): OriginalUri) -> ApiResponse {
    match ASSETS.iter().find(|(path, _, _)| *path == uri.path()) {
        Some((_, mime, body)) => asset(mime, "public, max-age=31536000, immutable", body),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub async fn frontend_notices() -> ApiResponse {
    asset("text/plain; charset=utf-8", "no-store", NOTICES)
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
