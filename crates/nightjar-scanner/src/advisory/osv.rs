use std::time::Duration;

use reqwest::{Client, Response, StatusCode, Url, header};
use serde::{Deserialize, Serialize};
use tokio::time::{Instant, timeout_at};

use super::{
    AdvisoryRecord, AdvisoryRef, IntelligenceProvider, MAX_BATCH, MAX_PAGE_TOKEN_BYTES,
    MAX_RESPONSE_BYTES, PageQuery, ProviderError, QueryPage, valid_id,
};

const CALL_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RETRY_AFTER: u64 = 300;

/// Client for OSV's fixed public API. Requests never follow redirects or use proxies.
#[derive(Clone)]
pub struct Osv {
    client: Client,
    origin: Url,
}

impl Osv {
    pub fn new() -> Result<Self, reqwest::Error> {
        Self::with_origin(
            Url::parse("https://api.osv.dev").expect("fixed valid OSV origin"),
            true,
        )
    }

    fn with_origin(origin: Url, https_only: bool) -> Result<Self, reqwest::Error> {
        let client = Client::builder()
            .https_only(https_only)
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(Duration::from_secs(3))
            .timeout(CALL_TIMEOUT)
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .user_agent("nightjar-dependency-scanner/0.1")
            .build()?;
        Ok(Self { client, origin })
    }

    async fn call(&self, url: Url, body: Option<Vec<u8>>) -> Result<Vec<u8>, ProviderError> {
        let deadline = Instant::now() + CALL_TIMEOUT;
        for attempt in 0..2 {
            if Instant::now() >= deadline {
                return Err(ProviderError::Timeout);
            }
            let result = timeout_at(deadline, self.exchange(url.clone(), body.as_deref()))
                .await
                .map_err(|_| ProviderError::Timeout)?;
            match result {
                Ok(bytes) => return Ok(bytes),
                Err(failure) if attempt == 0 && failure.retryable => continue,
                Err(failure) => return Err(failure.error),
            }
        }
        unreachable!("the final attempt returns")
    }

    async fn exchange(&self, url: Url, body: Option<&[u8]>) -> Result<Vec<u8>, Failure> {
        let mut request = match body {
            Some(bytes) => self
                .client
                .post(url)
                .header(header::CONTENT_TYPE, "application/json")
                .body(bytes.to_vec()),
            None => self.client.get(url),
        };
        request = request
            .header(header::ACCEPT, "application/json")
            .header(header::ACCEPT_ENCODING, "identity");
        let response = request.send().await.map_err(Failure::transport)?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(ProviderError::RateLimited {
                retry_after_seconds: retry_after(&response),
            }
            .into());
        }
        if status == StatusCode::NOT_FOUND {
            return Err(ProviderError::NotFound.into());
        }
        if status.is_redirection() {
            return Err(ProviderError::Redirect.into());
        }
        if status != StatusCode::OK {
            return Err(Failure {
                error: ProviderError::Unavailable,
                retryable: status.is_server_error(),
            });
        }
        read_body(response).await
    }

    fn endpoint(&self, segments: &[&str]) -> Url {
        let mut url = self.origin.clone();
        url.path_segments_mut()
            .expect("OSV origin is hierarchical")
            .pop_if_empty();
        url.path_segments_mut()
            .expect("OSV origin is hierarchical")
            .extend(segments);
        url
    }
}

impl IntelligenceProvider for Osv {
    fn source(&self) -> &'static str {
        "osv"
    }

    async fn query_page(&self, queries: &[PageQuery]) -> Result<Vec<QueryPage>, ProviderError> {
        if queries.is_empty() || queries.len() > MAX_BATCH {
            return Err(ProviderError::Budget);
        }
        let mut wire = Vec::with_capacity(queries.len());
        for query in queries {
            if query.package.name.is_empty()
                || query.package.name.len() > 1024
                || query.package.version.is_empty()
                || query.package.version.len() > 1024
            {
                return Err(ProviderError::Malformed);
            }
            if query
                .page_token
                .as_ref()
                .is_some_and(|token| token.is_empty() || token.len() > MAX_PAGE_TOKEN_BYTES)
            {
                return Err(ProviderError::Malformed);
            }
            wire.push(OsvQuery {
                package: OsvPackage {
                    ecosystem: query.package.ecosystem.osv_name().to_owned(),
                    name: query.package.name.clone(),
                },
                version: query.package.version.clone(),
                page_token: query.page_token.clone(),
            });
        }
        let body = serde_json::to_vec(&BatchRequest { queries: wire })
            .map_err(|_| ProviderError::Malformed)?;
        let bytes = self
            .call(self.endpoint(&["v1", "querybatch"]), Some(body))
            .await?;
        let response: BatchResponse =
            serde_json::from_slice(&bytes).map_err(|_| ProviderError::Malformed)?;
        if response.results.len() != queries.len() {
            return Err(ProviderError::Malformed);
        }
        response
            .results
            .into_iter()
            .map(|item| {
                if item
                    .next_page_token
                    .as_ref()
                    .is_some_and(|token| token.is_empty() || token.len() > MAX_PAGE_TOKEN_BYTES)
                {
                    return Err(ProviderError::Malformed);
                }
                let mut advisories = Vec::new();
                for vulnerability in item.vulns {
                    if !valid_id(&vulnerability.id) || vulnerability.modified.is_empty() {
                        return Err(ProviderError::Malformed);
                    }
                    advisories.push(AdvisoryRef {
                        id: vulnerability.id,
                        modified: vulnerability.modified,
                    });
                }
                advisories.sort_by(|a, b| (&a.id, &a.modified).cmp(&(&b.id, &b.modified)));
                advisories.dedup_by(|a, b| a.id == b.id && a.modified == b.modified);
                Ok(QueryPage {
                    advisories,
                    next_page_token: item.next_page_token,
                })
            })
            .collect()
    }

    async fn advisory(&self, reference: &AdvisoryRef) -> Result<AdvisoryRecord, ProviderError> {
        if !valid_id(&reference.id) {
            return Err(ProviderError::Malformed);
        }
        let bytes = self
            .call(self.endpoint(&["v1", "vulns", &reference.id]), None)
            .await?;
        AdvisoryRecord::decode(&bytes)
    }
}

#[derive(Serialize)]
struct BatchRequest {
    queries: Vec<OsvQuery>,
}
#[derive(Serialize)]
struct OsvQuery {
    package: OsvPackage,
    version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    page_token: Option<String>,
}
#[derive(Serialize)]
struct OsvPackage {
    ecosystem: String,
    name: String,
}
#[derive(Deserialize)]
struct BatchResponse {
    results: Vec<BatchResult>,
}
#[derive(Deserialize)]
struct BatchResult {
    #[serde(default)]
    vulns: Vec<BatchVulnerability>,
    #[serde(default)]
    next_page_token: Option<String>,
}
#[derive(Deserialize)]
struct BatchVulnerability {
    id: String,
    modified: String,
}

fn retry_after(response: &Response) -> Option<u64> {
    response
        .headers()
        .get(header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .parse::<u64>()
        .ok()
        .map(|value| value.min(MAX_RETRY_AFTER))
}

async fn read_body(mut response: Response) -> Result<Vec<u8>, Failure> {
    let mut encodings = response.headers().get_all(header::CONTENT_ENCODING).iter();
    if let Some(value) = encodings.next()
        && (value != "identity" || encodings.next().is_some())
    {
        return Err(ProviderError::Malformed.into());
    }
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(ProviderError::ResponseTooLarge.into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(Failure::transport)? {
        if chunk.len() > MAX_RESPONSE_BYTES - bytes.len() {
            return Err(ProviderError::ResponseTooLarge.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

struct Failure {
    error: ProviderError,
    retryable: bool,
}
impl Failure {
    fn transport(error: reqwest::Error) -> Self {
        Self {
            error: if error.is_timeout() {
                ProviderError::Timeout
            } else {
                ProviderError::Unavailable
            },
            retryable: error.is_timeout() || error.is_connect() || error.is_body(),
        }
    }
}
impl From<ProviderError> for Failure {
    fn from(error: ProviderError) -> Self {
        Self {
            error,
            retryable: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Ecosystem, PackageQuery};
    use super::*;
    use std::time::Duration;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path},
    };

    fn client(server: &MockServer) -> Osv {
        Osv::with_origin(Url::parse(&server.uri()).unwrap(), false).unwrap()
    }
    fn package() -> PackageQuery {
        PackageQuery {
            ecosystem: Ecosystem::Cargo,
            name: "serde".into(),
            version: "1.0.0".into(),
        }
    }
    fn query() -> PageQuery {
        PageQuery {
            package: package(),
            page_token: None,
        }
    }

    #[tokio::test]
    async fn parses_batch_and_omitted_vulns() {
        let server = MockServer::start().await;
        Mock::given(method("POST")).and(path("/v1/querybatch")).respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"results":[{"vulns":[{"id":"GHSA-abcd-efgh-ijkl","modified":"2025-01-01T00:00:00Z"}]},{}]}))).expect(1).mount(&server).await;
        let result = client(&server)
            .query_page(&[query(), query()])
            .await
            .unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].advisories[0].id, "GHSA-abcd-efgh-ijkl");
        assert!(result[1].advisories.is_empty());
    }

    #[tokio::test]
    async fn maps_rate_limits_and_rejects_cardinality() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/querybatch"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "999"))
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(
            client(&server).query_page(&[query()]).await.unwrap_err(),
            ProviderError::RateLimited {
                retry_after_seconds: Some(MAX_RETRY_AFTER)
            }
        );
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"results":[]})),
            )
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(
            client(&server).query_page(&[query()]).await.unwrap_err(),
            ProviderError::Malformed
        );
    }

    #[tokio::test]
    async fn rejects_redirects_and_bad_detail_identity() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/vulns/OSV-1"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://example.com"),
            )
            .expect(1)
            .mount(&server)
            .await;
        let reference = AdvisoryRef {
            id: "OSV-1".into(),
            modified: "2025".into(),
        };
        assert_eq!(
            client(&server).advisory(&reference).await.unwrap_err(),
            ProviderError::Redirect
        );
        let server = MockServer::start().await;
        Mock::given(method("GET")).respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({"id":"OSV-1","modified":"2025-01-01T00:00:00Z","summary":"fixture"}))).expect(1).mount(&server).await;
        assert!(client(&server).advisory(&reference).await.is_ok());
    }

    #[tokio::test]
    async fn retries_transient_server_error_once_within_logical_call() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(503).set_delay(Duration::from_millis(1)))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(serde_json::json!({"results":[{}]})),
            )
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(
            client(&server).query_page(&[query()]).await.unwrap().len(),
            1
        );
    }
}
