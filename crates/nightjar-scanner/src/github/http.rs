use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::{Client, Response, StatusCode, Url, header};
use serde::de::DeserializeOwned;
use tokio::time::{Instant, timeout_at};

use crate::Error;

const MAX_REQUESTS: usize = 12;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const SCAN_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_RETRY_AFTER: u64 = 300;
const MAX_ERROR_BODY: usize = 16 * 1024;

pub(super) fn client(https_only: bool) -> Result<Client, reqwest::Error> {
    Client::builder()
        .https_only(https_only)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(3))
        .timeout(REQUEST_TIMEOUT)
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .no_zstd()
        .user_agent("nightjar-dependency-scanner/0.1")
        .build()
}

pub(super) struct Requests<'a> {
    client: &'a Client,
    remaining: usize,
    deadline: Instant,
}

impl<'a> Requests<'a> {
    pub(super) fn new(client: &'a Client) -> Self {
        Self {
            client,
            remaining: MAX_REQUESTS,
            deadline: Instant::now() + SCAN_TIMEOUT,
        }
    }

    pub(super) async fn get<T: DeserializeOwned>(
        &mut self,
        url: Url,
        max_bytes: usize,
    ) -> Result<T, Error> {
        for attempt in 0..2 {
            if Instant::now() >= self.deadline {
                return Err(Error::Timeout);
            }
            if self.remaining == 0 {
                return Err(Error::RequestBudget);
            }
            self.remaining -= 1;

            let result = timeout_at(self.deadline, self.exchange(url.clone(), max_bytes))
                .await
                .map_err(|_| Error::Timeout)?;
            match result {
                Ok(bytes) => {
                    return serde_json::from_slice(&bytes).map_err(|_| Error::MalformedResponse);
                }
                Err(failure) if attempt == 0 && failure.retryable && self.remaining > 0 => {}
                Err(failure) => return Err(failure.error),
            }
        }
        unreachable!("the last attempt returns")
    }

    async fn exchange(&self, url: Url, max_bytes: usize) -> Result<Vec<u8>, Failure> {
        let response = self
            .client
            .get(url)
            .header(header::ACCEPT, "application/vnd.github+json")
            .header(header::ACCEPT_ENCODING, "identity")
            .header("x-github-api-version", "2026-03-10")
            .send()
            .await
            .map_err(Failure::transport)?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::FORBIDDEN {
            let retry_after_seconds = retry_after(&response);
            let remaining = response.headers().get("x-ratelimit-remaining");
            if status == StatusCode::TOO_MANY_REQUESTS
                || response.headers().contains_key(header::RETRY_AFTER)
                || remaining.is_some_and(|value| value == "0")
            {
                return Err(Error::RateLimited {
                    retry_after_seconds,
                }
                .into());
            }
            if let Ok(body) = read_body(response, MAX_ERROR_BODY).await
                && let Ok(payload) = serde_json::from_slice::<GitHubError>(&body)
                && payload.message.to_ascii_lowercase().contains("rate limit")
            {
                return Err(Error::RateLimited {
                    retry_after_seconds,
                }
                .into());
            }
            return Err(Error::Upstream.into());
        }
        if status == StatusCode::NOT_FOUND {
            return Err(Error::NotFound.into());
        }
        if status.is_redirection() {
            return Err(Error::Redirect.into());
        }
        if status != StatusCode::OK {
            return Err(Failure {
                error: Error::Upstream,
                retryable: status.is_server_error(),
            });
        }
        read_body(response, max_bytes).await
    }
}

#[derive(serde::Deserialize)]
struct GitHubError {
    message: String,
}

fn retry_after(response: &Response) -> Option<u64> {
    let seconds = |name| {
        response
            .headers()
            .get(name)?
            .to_str()
            .ok()?
            .parse::<u64>()
            .ok()
    };
    seconds(header::RETRY_AFTER.as_str())
        .or_else(|| {
            let reset = seconds("x-ratelimit-reset")?;
            let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
            Some(reset.saturating_sub(now))
        })
        .map(|delay| delay.min(MAX_RETRY_AFTER))
}

async fn read_body(mut response: Response, limit: usize) -> Result<Vec<u8>, Failure> {
    let mut encodings = response.headers().get_all(header::CONTENT_ENCODING).iter();
    if let Some(encoding) = encodings.next()
        && (encoding != "identity" || encodings.next().is_some())
    {
        return Err(Error::MalformedResponse.into());
    }
    if response
        .content_length()
        .is_some_and(|size| size > limit as u64)
    {
        return Err(Error::ResponseTooLarge.into());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(Failure::transport)? {
        if chunk.len() > limit - bytes.len() {
            return Err(Error::ResponseTooLarge.into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

struct Failure {
    error: Error,
    retryable: bool,
}

impl Failure {
    fn transport(error: reqwest::Error) -> Self {
        Self {
            error: if error.is_timeout() {
                Error::Timeout
            } else {
                Error::Upstream
            },
            retryable: error.is_timeout() || error.is_connect() || error.is_body(),
        }
    }
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self {
            error,
            retryable: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use serde_json::Value;
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};

    use super::*;

    #[tokio::test]
    async fn stream_limit_applies_to_chunked_body_without_content_length() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            stream.write_all(
                b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n6\r\n123456\r\n6\r\n789ABC\r\n0\r\n\r\n",
            ).unwrap();
        });
        let client = client(false).unwrap();
        let result = Requests::new(&client).get::<Value>(url, 10).await;
        assert_eq!(result, Err(Error::ResponseTooLarge));
        server.join().unwrap();
    }

    #[tokio::test]
    async fn rejects_declared_oversize_and_compression() {
        for (response, expected) in [
            (
                ResponseTemplate::new(200).set_body_bytes(vec![0; 11]),
                Error::ResponseTooLarge,
            ),
            (
                ResponseTemplate::new(200).insert_header("content-encoding", "gzip"),
                Error::MalformedResponse,
            ),
        ] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(response)
                .expect(1)
                .mount(&server)
                .await;
            let client = client(false).unwrap();
            let result = Requests::new(&client)
                .get::<Value>(Url::parse(&server.uri()).unwrap(), 10)
                .await;
            assert_eq!(result, Err(expected));
        }
    }

    #[tokio::test]
    async fn exhausts_absolute_deadline_without_retry() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(300)))
            .expect(1)
            .mount(&server)
            .await;
        let client = client(false).unwrap();
        let mut requests = Requests {
            deadline: Instant::now() + Duration::from_millis(150),
            ..Requests::new(&client)
        };
        let result = requests
            .get::<Value>(Url::parse(&server.uri()).unwrap(), 100)
            .await;
        assert_eq!(result, Err(Error::Timeout));
        assert_eq!(requests.remaining, MAX_REQUESTS - 1);
    }

    #[tokio::test]
    async fn classifies_secondary_rate_limit_without_exposing_the_body() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(403).set_body_json(serde_json::json!({
                "message": "You have exceeded a secondary rate limit."
            })))
            .expect(1)
            .mount(&server)
            .await;
        let client = client(false).unwrap();
        let result = Requests::new(&client)
            .get::<Value>(Url::parse(&server.uri()).unwrap(), 100)
            .await;
        assert_eq!(
            result,
            Err(Error::RateLimited {
                retry_after_seconds: None
            })
        );
    }
}
