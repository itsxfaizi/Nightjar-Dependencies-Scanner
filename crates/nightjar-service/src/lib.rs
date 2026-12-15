use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequest, Request, State, rejection::JsonRejection},
    http::{HeaderValue, StatusCode, header::CONTENT_TYPE},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use nightjar_scanner::{Error, GitHub, RepoRequest, advisory::Osv};
use pipeline::{ScanFailure, ScanInput};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

mod pipeline;
mod ui;

const MAX_REQUEST_BYTES: usize = 8 * 1024;
const BODY_READ_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RETRY_AFTER_SECONDS: u64 = 300;
const SCAN_TIMEOUT: Duration = Duration::from_secs(35);
const SCAN_CONCURRENCY: usize = 4;
const ADMISSION_WINDOW: Duration = Duration::from_secs(3600);

type ScanFuture = Pin<Box<dyn Future<Output = Result<Vec<u8>, ScanFailure>> + Send>>;
type ScanWork = Arc<dyn Fn(RepoRequest) -> ScanFuture + Send + Sync>;

#[derive(Clone)]
struct AppState {
    github: GitHub,
    scan: ScanWork,
    scan_slots: Arc<Semaphore>,
    admission: Option<Arc<AdmissionBudget>>,
}

/// Bounded rolling-hour admission budget, charged only after a whole-scan permit.
struct AdmissionBudget {
    per_hour: usize,
    starts: Mutex<VecDeque<Instant>>,
}

impl AdmissionBudget {
    fn new(per_hour: usize) -> Self {
        Self {
            per_hour,
            starts: Mutex::new(VecDeque::new()),
        }
    }

    fn charge(&self) -> Result<(), ScanFailure> {
        let mut starts = self.starts.lock().map_err(|_| ScanFailure::busy())?;
        let now = Instant::now();
        let cutoff = now - ADMISSION_WINDOW;
        while starts.front().is_some_and(|start| *start < cutoff) {
            starts.pop_front();
        }
        if starts.len() >= self.per_hour {
            let retry = starts.front().map_or(1, |start| {
                (*start + ADMISSION_WINDOW - now).as_secs().max(1)
            });
            return Err(ScanFailure::rate_limited(retry));
        }
        starts.push_back(now);
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ErrorBody {
    error: &'static str,
    message: &'static str,
}

fn default_scan_slots() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(SCAN_CONCURRENCY))
}

pub fn app(github: GitHub, osv: Osv) -> Router {
    let scan_github = github.clone();
    let scan_osv = osv.clone();
    let scan: ScanWork = Arc::new(move |repo| {
        let github = scan_github.clone();
        let osv = scan_osv.clone();
        Box::pin(async move {
            let ingestion = github.ingest(repo).await.map_err(ScanFailure::upstream)?;
            pipeline::build_report(&ingestion, osv).await
        })
    });
    app_with_scan(github, scan, default_scan_slots(), None)
}

fn app_with_scan(
    github: GitHub,
    scan_work: ScanWork,
    scan_slots: Arc<Semaphore>,
    admission: Option<Arc<AdmissionBudget>>,
) -> Router {
    Router::new()
        .route("/", get(ui::index))
        .route("/assets/{*path}", get(ui::hashed_asset))
        .route("/licenses/frontend", get(ui::frontend_notices))
        .route("/ingest", post(ingest))
        .route("/api/scan", post(scan))
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        .layer(axum::middleware::from_fn(ui::security_headers))
        .with_state(AppState {
            github,
            scan: scan_work,
            scan_slots,
            admission,
        })
}

/// Build the public router with an optional hourly admission budget.
pub fn app_with_admission(github: GitHub, osv: Osv, scans_per_hour: Option<usize>) -> Router {
    let scan_github = github.clone();
    let scan_osv = osv.clone();
    let scan: ScanWork = Arc::new(move |repo| {
        let github = scan_github.clone();
        let osv = scan_osv.clone();
        Box::pin(async move {
            let ingestion = github.ingest(repo).await.map_err(ScanFailure::upstream)?;
            pipeline::build_report(&ingestion, osv).await
        })
    });
    let admission = scans_per_hour.map(|limit| Arc::new(AdmissionBudget::new(limit)));
    app_with_scan(github, scan, default_scan_slots(), admission)
}

#[cfg(test)]
fn app_with_default_scan(scan_work: ScanWork) -> Router {
    app_with_scan(
        GitHub::new().expect("GitHub client"),
        scan_work,
        default_scan_slots(),
        None,
    )
}

pub(crate) fn error_parts(error: &Error) -> (StatusCode, &'static str, &'static str, Option<u64>) {
    if let Error::RateLimited {
        retry_after_seconds,
    } = error
    {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            "upstream_rate_limited",
            "The repository service is rate limited.",
            *retry_after_seconds,
        );
    }
    let (status, code, message) = match error {
        Error::InvalidRepository | Error::InvalidCommit => (
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Repository or commit is invalid.",
        ),
        Error::Busy | Error::RequestBudget => (
            StatusCode::SERVICE_UNAVAILABLE,
            "temporarily_unavailable",
            "The service is temporarily at capacity.",
        ),
        Error::Timeout => (
            StatusCode::GATEWAY_TIMEOUT,
            "upstream_timeout",
            "The repository service did not respond in time.",
        ),
        Error::Upstream => (
            StatusCode::BAD_GATEWAY,
            "upstream_error",
            "The repository service could not be reached.",
        ),
        Error::RateLimited { .. } => unreachable!("rate limit handled above"),
        Error::NotFound => (
            StatusCode::NOT_FOUND,
            "repository_not_found",
            "Repository or commit was not found.",
        ),
        Error::NonPublicRepository => (
            StatusCode::FORBIDDEN,
            "repository_not_public",
            "Repository must be public.",
        ),
        Error::Redirect => (
            StatusCode::BAD_GATEWAY,
            "upstream_redirect",
            "Repository moved; use its current URL.",
        ),
        Error::ResponseTooLarge => (
            StatusCode::BAD_GATEWAY,
            "upstream_response_too_large",
            "Repository service response exceeded its limit.",
        ),
        Error::MalformedResponse => (
            StatusCode::BAD_GATEWAY,
            "upstream_malformed_response",
            "Repository service returned an invalid response.",
        ),
    };
    (status, code, message, None)
}

async fn read_json(request: Request) -> Result<ScanInput, Response> {
    if !has_json_content_type(request.headers()) {
        return Err(api_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "Content-Type must be application/json.",
        ));
    }
    match tokio::time::timeout(
        BODY_READ_TIMEOUT,
        Json::<ScanInput>::from_request(request, &()),
    )
    .await
    {
        Err(_) => Err(api_error(
            StatusCode::REQUEST_TIMEOUT,
            "request_body_timeout",
            "Reading the request body exceeded the time limit.",
        )),
        Ok(Ok(Json(input))) => Ok(input),
        Ok(Err(error)) if error.status() == StatusCode::PAYLOAD_TOO_LARGE => Err(api_error(
            StatusCode::PAYLOAD_TOO_LARGE,
            "request_too_large",
            "Request body exceeds the 8 KiB limit.",
        )),
        Ok(Err(JsonRejection::BytesRejection(_))) => Err(api_error(
            StatusCode::BAD_REQUEST,
            "request_body_read_failed",
            "The request body could not be read.",
        )),
        Ok(Err(_)) => Err(api_error(
            StatusCode::BAD_REQUEST,
            "invalid_request",
            "Expected JSON with a repository and optional commit.",
        )),
    }
}

async fn ingest(State(state): State<AppState>, request: Request) -> Response {
    let input = match read_json(request).await {
        Ok(input) => input,
        Err(response) => return response,
    };
    let repo = match pipeline::parse_request(&input) {
        Ok(repo) => repo,
        Err(error) => return error_response(error),
    };

    tracing::info!("ingestion started");
    match state.github.ingest(repo).await {
        Ok(result) => ingestion_response(result),
        Err(error) => error_response(error),
    }
}

async fn with_scan_permit<F, Fut, T>(
    slots: &Arc<Semaphore>,
    limit: Duration,
    admission: Option<&AdmissionBudget>,
    work: F,
) -> Result<T, ScanFailure>
where
    F: FnOnce() -> Fut + Send,
    Fut: std::future::Future<Output = Result<T, ScanFailure>> + Send,
    T: Send,
{
    let permit = slots
        .clone()
        .try_acquire_owned()
        .map_err(|_| ScanFailure::busy())?;
    let _permit = permit;
    if let Some(budget) = admission {
        budget.charge()?;
    }
    match tokio::time::timeout(limit, work()).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(ScanFailure::timeout()),
    }
}

async fn scan_with<F, Fut>(state: &AppState, request: Request, work: F) -> Response
where
    F: FnOnce(nightjar_scanner::RepoRequest) -> Fut + Send,
    Fut: std::future::Future<Output = Result<Vec<u8>, ScanFailure>> + Send,
{
    let input = match read_json(request).await {
        Ok(input) => input,
        Err(response) => return response,
    };
    let repo = match pipeline::parse_request(&input) {
        Ok(repo) => repo,
        Err(error) => return error_response(error),
    };

    tracing::info!("scan started");
    let slots = state.scan_slots.clone();
    let admission = state.admission.as_deref();
    let result = with_scan_permit(&slots, SCAN_TIMEOUT, admission, move || work(repo)).await;

    match result {
        Ok(json) => (
            StatusCode::OK,
            [(CONTENT_TYPE, "application/json")],
            axum::body::Body::from(json),
        )
            .into_response(),
        Err(failure) => {
            if failure.status == StatusCode::SERVICE_UNAVAILABLE.as_u16() {
                tracing::warn!(error = failure.code, "scan rejected: at capacity");
            } else if failure.status == StatusCode::GATEWAY_TIMEOUT.as_u16() {
                tracing::warn!(error = failure.code, "scan timed out");
            }
            failure.response()
        }
    }
}

async fn scan(State(state): State<AppState>, request: Request) -> Response {
    let scan = state.scan.clone();
    scan_with(&state.clone(), request, move |repo| scan(repo)).await
}

fn ingestion_response(result: nightjar_scanner::Ingestion) -> Response {
    let status = if result.status == nightjar_scanner::IngestionStatus::Failed {
        StatusCode::BAD_GATEWAY
    } else {
        StatusCode::OK
    };
    tracing::info!(
        status = status.as_u16(),
        outcome = ?result.status,
        files = result.files.len(),
        "ingestion finished"
    );
    (status, Json(result)).into_response()
}

fn has_json_content_type(headers: &axum::http::HeaderMap) -> bool {
    let mut values = headers.get_all(CONTENT_TYPE).iter();
    let Some(value) = values.next() else {
        return false;
    };
    if values.next().is_some() {
        return false;
    }
    let Ok(value) = value.to_str() else {
        return false;
    };
    value
        .split_once(';')
        .map_or(value, |(media_type, _)| media_type)
        .trim()
        .eq_ignore_ascii_case("application/json")
}

fn api_error(status: StatusCode, error: &'static str, message: &'static str) -> Response {
    (status, Json(ErrorBody { error, message })).into_response()
}

fn error_response(error: Error) -> Response {
    let (status, code, message, retry_after) = error_parts(&error);
    let mut response = api_error(status, code, message);
    if let Some(seconds) = retry_after {
        let bounded = seconds.min(MAX_RETRY_AFTER_SECONDS);
        if let Ok(value) = HeaderValue::from_str(&bounded.to_string()) {
            response.headers_mut().insert("retry-after", value);
        }
    }
    let client_rejection = matches!(
        status,
        StatusCode::BAD_REQUEST
            | StatusCode::PAYLOAD_TOO_LARGE
            | StatusCode::UNSUPPORTED_MEDIA_TYPE
            | StatusCode::REQUEST_TIMEOUT
    ) && matches!(
        code,
        "invalid_request"
            | "request_too_large"
            | "unsupported_media_type"
            | "request_body_read_failed"
            | "request_body_timeout"
    );
    tracing::warn!(
        status = status.as_u16(),
        error = code,
        kind = if client_rejection {
            "request_rejected"
        } else {
            "ingestion_failed"
        },
        "{}",
        if client_rejection {
            "request rejected"
        } else {
            "ingestion failed"
        }
    );
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{
        body::{Body, to_bytes},
        http::Request as HttpRequest,
    };
    use tower::ServiceExt;

    #[test]
    fn maps_common_errors_without_exposing_details() {
        for (error, expected) in [
            (Error::InvalidRepository, StatusCode::BAD_REQUEST),
            (Error::NotFound, StatusCode::NOT_FOUND),
            (Error::Busy, StatusCode::SERVICE_UNAVAILABLE),
        ] {
            let response = error_response(error);
            assert_eq!(response.status(), expected);
        }
    }

    #[tokio::test]
    async fn rejects_malformed_json_before_network_access() {
        let service = app(
            GitHub::new().expect("GitHub client"),
            Osv::new().expect("OSV client"),
        );
        let response = service
            .oneshot(
                HttpRequest::post("/ingest")
                    .header(CONTENT_TYPE, "application/json; charset=utf-8")
                    .body(Body::from("{"))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .expect("response body");
        assert!(
            std::str::from_utf8(&body)
                .unwrap()
                .contains("invalid_request")
        );
    }

    #[tokio::test]
    async fn rejects_oversized_body_before_network_access() {
        let service = app(
            GitHub::new().expect("GitHub client"),
            Osv::new().expect("OSV client"),
        );
        let response = service
            .oneshot(
                HttpRequest::post("/ingest")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(vec![b'x'; MAX_REQUEST_BYTES + 1]))
                    .expect("request"),
            )
            .await
            .expect("response");
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test]
    async fn times_out_before_ingestion_when_body_stalls() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(listener, app(GitHub::new().unwrap(), Osv::new().unwrap()))
                .await
                .unwrap();
        });
        let mut connection = tokio::net::TcpStream::connect(address).await.unwrap();
        connection.write_all(
            b"POST /ingest HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 10\r\nConnection: close\r\n\r\n{",
        ).await.unwrap();
        let mut response = Vec::new();
        tokio::time::timeout(
            Duration::from_secs(8),
            connection.read_to_end(&mut response),
        )
        .await
        .unwrap()
        .unwrap();
        server.abort();
        let response = std::str::from_utf8(&response).unwrap();
        assert!(response.starts_with("HTTP/1.1 408"));
        assert!(response.contains("request_body_timeout"));
    }

    #[tokio::test]
    async fn requires_one_application_json_content_type_before_network_access() {
        let service = app(
            GitHub::new().expect("GitHub client"),
            Osv::new().expect("OSV client"),
        );
        for request in [
            HttpRequest::post("/ingest").body(Body::from("{}")).unwrap(),
            HttpRequest::post("/ingest")
                .header(CONTENT_TYPE, "text/plain")
                .body(Body::from("{}"))
                .unwrap(),
            HttpRequest::post("/ingest")
                .header(CONTENT_TYPE, "application/json")
                .header(CONTENT_TYPE, "text/plain")
                .body(Body::from("{}"))
                .unwrap(),
        ] {
            let response = service.clone().oneshot(request).await.unwrap();
            assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
        }
    }

    #[test]
    fn keeps_bounded_retry_after_on_rate_limit() {
        let response = error_response(Error::RateLimited {
            retry_after_seconds: Some(u64::MAX),
        });
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers()["retry-after"], "300");
    }

    #[tokio::test]
    async fn failed_ingestion_uses_bad_gateway_and_keeps_result_body() {
        let commit = serde_json::from_str("\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"").unwrap();
        let tree = serde_json::from_str("\"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\"").unwrap();
        let result = nightjar_scanner::Ingestion {
            repository: "https://github.com/example/project".to_owned(),
            commit,
            tree,
            status: nightjar_scanner::IngestionStatus::Failed,
            files: vec![],
            issues: vec![],
            omitted_issues: 0,
        };
        let response = ingestion_response(result);
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .expect("response body");
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["status"], "failed");
    }

    #[tokio::test]
    async fn serves_accessible_ui_and_assets_with_security_headers() {
        let service = app(
            GitHub::new().expect("GitHub client"),
            Osv::new().expect("OSV client"),
        );
        let response = service
            .clone()
            .oneshot(HttpRequest::get("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()[CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("text/html")
        );
        assert!(
            response.headers()[axum::http::header::CONTENT_SECURITY_POLICY]
                .to_str()
                .unwrap()
                .contains("default-src 'self'")
        );
        let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        let html = std::str::from_utf8(&body).unwrap();
        assert!(html.contains("id=\"root\""));
        for &(path, mime, _) in ui::ASSETS {
            let response = service
                .clone()
                .oneshot(HttpRequest::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            assert_eq!(response.headers()[CONTENT_TYPE], mime);
            assert_eq!(
                response.headers()["cache-control"],
                "public, max-age=31536000, immutable"
            );
            assert_eq!(response.headers()["x-content-type-options"], "nosniff");
            if mime.starts_with("text/javascript") {
                let body = to_bytes(response.into_body(), usize::MAX).await.unwrap();
                let script = std::str::from_utf8(&body).unwrap();
                assert!(script.contains("/api/scan"));
                assert!(script.contains("No fixed versions recorded"));
            }
        }

        for path in [
            "/assets/missing.js",
            "/assets/../index.html",
            "/assets/%2e%2e/index.html",
            "/assets/%2e%2e%2f.vite%2ffrontend-notices.txt",
            "/.vite/nightjar-assets.json",
        ] {
            let response = service
                .clone()
                .oneshot(HttpRequest::get(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), StatusCode::NOT_FOUND, "{path}");
        }
    }

    #[tokio::test]
    async fn scan_validates_before_network_access() {
        let service = app(
            GitHub::new().expect("GitHub client"),
            Osv::new().expect("OSV client"),
        );
        let cases = [
            (r#"{"repository":"https://example.com/a/b"}"#, 400),
            (
                r#"{"repository":"https://github.com/a/b","commit":"abc"}"#,
                400,
            ),
            (
                r#"{"repository":"https://github.com/a/b","unknown":true}"#,
                400,
            ),
        ];
        for (body, expected) in cases {
            let response = service
                .clone()
                .oneshot(
                    HttpRequest::post("/api/scan")
                        .header(CONTENT_TYPE, "application/json")
                        .body(Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), expected, "body {body}");
            let payload = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
                .await
                .unwrap();
            assert!(std::str::from_utf8(&payload).unwrap().contains("error"));
        }
    }

    #[tokio::test]
    async fn scan_requires_json_and_enforces_body_limit() {
        let service = app(
            GitHub::new().expect("GitHub client"),
            Osv::new().expect("OSV client"),
        );
        let response = service
            .clone()
            .oneshot(
                HttpRequest::post("/api/scan")
                    .header(CONTENT_TYPE, "text/plain")
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);

        let response = service
            .clone()
            .oneshot(
                HttpRequest::post("/api/scan")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(vec![b'x'; MAX_REQUEST_BYTES + 1]))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn scan_permit_admits_four_and_rejects_fifth() {
        let slots = Arc::new(Semaphore::new(4));
        let start = Arc::new(tokio::sync::Barrier::new(5));
        let hold = Arc::new(tokio::sync::Barrier::new(5));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let slots = slots.clone();
            let start = start.clone();
            let hold = hold.clone();
            handles.push(tokio::spawn(async move {
                with_scan_permit(&slots, Duration::from_secs(5), None, || async {
                    start.wait().await;
                    hold.wait().await;
                    Ok::<_, ScanFailure>(())
                })
                .await
            }));
        }

        start.wait().await;
        let fifth = with_scan_permit(&slots, Duration::from_secs(1), None, || async {
            Ok::<(), ScanFailure>(())
        })
        .await;
        assert!(matches!(
            fifth,
            Err(ScanFailure {
                code: "scan_busy",
                ..
            })
        ));
        hold.wait().await;
        for handle in handles {
            assert!(handle.await.unwrap().is_ok());
        }
        assert!(
            with_scan_permit(&slots, Duration::from_secs(1), None, || async {
                Ok::<(), ScanFailure>(())
            })
            .await
            .is_ok()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn default_router_admits_four_and_rejects_fifth() {
        let start = Arc::new(tokio::sync::Barrier::new(4));
        let gate = Arc::new(Semaphore::new(4));
        let entered = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let entered_count = entered.clone();
        let mut gate_holds = Vec::new();
        for _ in 0..4 {
            gate_holds.push(gate.clone().acquire_owned().await.expect("gate permit"));
        }
        let scan: ScanWork = Arc::new(move |_repo| {
            let entered = entered.clone();
            let gate = gate.clone();
            Box::pin(async move {
                entered.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _permit = gate.clone().acquire_owned().await.expect("gate");
                Ok::<_, ScanFailure>(br#"{"ok":true}"#.to_vec())
            })
        });
        let service = app_with_default_scan(scan);
        fn scan_request() -> axum::http::Request<Body> {
            HttpRequest::post("/api/scan")
                .header(CONTENT_TYPE, "application/json")
                .body(Body::from(r#"{"repository":"https://github.com/a/b"}"#))
                .unwrap()
        }
        let mut handles = Vec::new();
        for _ in 0..4 {
            let service = service.clone();
            let start = start.clone();
            handles.push(tokio::spawn(async move {
                start.wait().await;
                service.oneshot(scan_request()).await.unwrap()
            }));
        }
        let deadline = tokio::time::Instant::now() + Duration::from_secs(2);
        while entered_count.load(std::sync::atomic::Ordering::SeqCst) < 4 {
            assert!(
                tokio::time::Instant::now() < deadline,
                "four scans did not start"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let fifth = tokio::time::timeout(
            Duration::from_secs(2),
            service.clone().oneshot(scan_request()),
        )
        .await
        .expect("fifth request was not rejected while four scans held permits")
        .unwrap();
        assert_eq!(fifth.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            fifth
                .headers()
                .get("retry-after")
                .map(|value| value.to_str().unwrap()),
            Some("1")
        );
        let body = to_bytes(fifth.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "scan_busy");

        drop(gate_holds);
        let mut ok = 0;
        for handle in handles {
            let response = handle.await.unwrap();
            assert_eq!(response.status(), StatusCode::OK);
            let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
                .await
                .unwrap();
            assert_eq!(body.as_ref(), br#"{"ok":true}"#);
            ok += 1;
        }
        assert_eq!(ok, 4);

        let response = service
            .clone()
            .oneshot(
                HttpRequest::post("/api/scan")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"repository":"https://github.com/a/b"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn scan_permit_released_after_failure() {
        let slots = Arc::new(Semaphore::new(1));
        let failure = ScanFailure {
            status: 500,
            code: "test_failure",
            message: "test".into(),
            retry_after: None,
        };
        let result = with_scan_permit(&slots, Duration::from_secs(1), None, || async {
            Err::<(), ScanFailure>(failure)
        })
        .await;
        assert!(result.is_err());
        assert!(slots.try_acquire_owned().is_ok());
    }

    #[tokio::test]
    async fn scan_permit_released_after_timeout() {
        let slots = Arc::new(Semaphore::new(1));
        let result = with_scan_permit(&slots, Duration::from_millis(20), None, || async {
            std::future::pending::<Result<(), ScanFailure>>().await
        })
        .await;
        assert!(matches!(
            result,
            Err(ScanFailure {
                code: "scan_timeout",
                ..
            })
        ));
        assert!(slots.try_acquire_owned().is_ok());
    }

    #[tokio::test]
    async fn scan_permit_held_during_synchronous_work() {
        let slots = Arc::new(Semaphore::new(1));
        let started = std::time::Instant::now();
        let result = with_scan_permit(&slots, Duration::from_millis(50), None, || async {
            let deadline = std::time::Instant::now() + Duration::from_millis(150);
            while std::time::Instant::now() < deadline {
                std::hint::spin_loop();
            }
            Ok::<(), ScanFailure>(())
        })
        .await;
        assert!(result.is_ok(), "timeout must not preempt synchronous work");
        assert!(started.elapsed() >= Duration::from_millis(150));
        assert!(slots.try_acquire_owned().is_ok());
    }

    #[tokio::test]
    async fn scan_success_returns_200_json_and_releases_permit() {
        let state = AppState {
            github: GitHub::new().expect("GitHub client"),
            scan: Arc::new(|_| {
                Box::pin(async { Ok::<_, ScanFailure>(br#"{"ok":true}"#.to_vec()) })
            }),
            scan_slots: Arc::new(Semaphore::new(2)),
            admission: None,
        };
        let request = HttpRequest::post("/api/scan")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"repository":"https://github.com/a/b"}"#))
            .unwrap();
        let response = scan_with(&state, request, |_repo| async {
            Ok::<_, ScanFailure>(br#"{"ok":true}"#.to_vec())
        })
        .await;
        assert_eq!(response.status(), StatusCode::OK);
        assert!(
            response.headers()[CONTENT_TYPE]
                .to_str()
                .unwrap()
                .starts_with("application/json")
        );
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();
        assert_eq!(body.as_ref(), br#"{"ok":true}"#);
        assert!(state.scan_slots.try_acquire_owned().is_ok());
    }

    #[tokio::test]
    async fn scan_returns_503_when_whole_scan_limit_is_saturated() {
        let slots = Arc::new(Semaphore::new(1));
        let _permit = slots.clone().try_acquire_owned().expect("test permit");
        let scan: ScanWork =
            Arc::new(|_| Box::pin(async { Ok::<_, ScanFailure>(br#"{"ok":true}"#.to_vec()) }));
        let service = app_with_scan(GitHub::new().expect("GitHub client"), scan, slots, None);
        let response = service
            .clone()
            .oneshot(
                HttpRequest::post("/api/scan")
                    .header(CONTENT_TYPE, "application/json")
                    .body(Body::from(r#"{"repository":"https://github.com/a/b"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers().get("retry-after").unwrap(), "1");
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "scan_busy");
    }

    fn scan_request() -> axum::http::Request<Body> {
        HttpRequest::post("/api/scan")
            .header(CONTENT_TYPE, "application/json")
            .body(Body::from(r#"{"repository":"https://github.com/a/b"}"#))
            .unwrap()
    }

    #[tokio::test]
    async fn scan_enforces_hourly_admission_after_permit() {
        let slots = Arc::new(Semaphore::new(2));
        let admission = Arc::new(AdmissionBudget::new(1));
        let state = AppState {
            github: GitHub::new().expect("GitHub client"),
            scan: Arc::new(|_| {
                Box::pin(async { Ok::<_, ScanFailure>(br#"{"ok":true}"#.to_vec()) })
            }),
            scan_slots: slots.clone(),
            admission: Some(admission.clone()),
        };
        let service = app_with_scan(
            GitHub::new().expect("GitHub client"),
            state.scan,
            slots,
            Some(admission),
        );

        let response = service.clone().oneshot(scan_request()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let response = service.clone().oneshot(scan_request()).await.unwrap();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers().get("retry-after").unwrap(), "300");
        let body = to_bytes(response.into_body(), MAX_REQUEST_BYTES)
            .await
            .unwrap();
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["error"], "scan_rate_limited");
    }

    #[tokio::test]
    async fn admission_is_charged_after_whole_scan_permit() {
        let slots = Arc::new(Semaphore::new(1));
        let _held = slots.clone().try_acquire_owned().expect("held permit");
        let admission = Arc::new(AdmissionBudget::new(1));
        let scan: ScanWork =
            Arc::new(|_| Box::pin(async { Ok::<_, ScanFailure>(br#"{"ok":true}"#.to_vec()) }));
        let service = app_with_scan(
            GitHub::new().expect("GitHub client"),
            scan,
            slots.clone(),
            Some(admission),
        );

        let response = service.clone().oneshot(scan_request()).await.unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers().get("retry-after").unwrap(), "1");

        drop(_held);
        let response = service.clone().oneshot(scan_request()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);

        let response = service.clone().oneshot(scan_request()).await.unwrap();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers().get("retry-after").unwrap(), "300");
    }

    #[tokio::test]
    async fn local_mode_without_budget_still_allows_scans() {
        let slots = Arc::new(Semaphore::new(2));
        let scan: ScanWork =
            Arc::new(|_| Box::pin(async { Ok::<_, ScanFailure>(br#"{"ok":true}"#.to_vec()) }));
        let service = app_with_scan(GitHub::new().expect("GitHub client"), scan, slots, None);

        let response = service.clone().oneshot(scan_request()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let response = service.clone().oneshot(scan_request()).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }
}
