use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoRequest {
    pub(crate) owner: String,
    pub(crate) name: String,
    pub(crate) commit: Option<ObjectId>,
}

impl RepoRequest {
    /// Accept a canonical GitHub repository URL and optionally a full Git object ID.
    pub fn parse(repository: &str, commit: Option<&str>) -> Result<Self, Error> {
        let (host, path) = repository
            .strip_prefix("https://")
            .and_then(|url| url.split_once('/'))
            .ok_or(Error::InvalidRepository)?;
        if !host.eq_ignore_ascii_case("github.com") {
            return Err(Error::InvalidRepository);
        }
        let (owner, name) = path.split_once('/').ok_or(Error::InvalidRepository)?;
        if !valid_owner(owner) || !valid_name(name) {
            return Err(Error::InvalidRepository);
        }
        let commit = commit
            .map(|value| ObjectId::parse(value).ok_or(Error::InvalidCommit))
            .transpose()?;
        Ok(Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
            commit,
        })
    }
}

fn valid_owner(owner: &str) -> bool {
    (1..=39).contains(&owner.len())
        && !owner.starts_with('-')
        && !owner.ends_with('-')
        && owner
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

fn valid_name(name: &str) -> bool {
    (1..=100).contains(&name.len())
        && !matches!(name, "." | "..")
        && !name.to_ascii_lowercase().ends_with(".git")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(try_from = "String")]
pub struct ObjectId(String);

impl ObjectId {
    fn parse(value: &str) -> Option<Self> {
        (value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| Self(value.to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for ObjectId {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or("invalid Git object ID")
    }
}

#[derive(Debug, Error, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Error {
    #[error("expected a canonical HTTPS GitHub repository URL")]
    InvalidRepository,
    #[error("expected a full 40-character hexadecimal commit ID")]
    InvalidCommit,
    #[error("all ingestion slots are in use")]
    Busy,
    #[error("GitHub request or scan deadline exceeded")]
    Timeout,
    #[error("GitHub rate limit reached")]
    RateLimited { retry_after_seconds: Option<u64> },
    #[error("GitHub repository, reference or object was not found")]
    NotFound,
    #[error("repository visibility is outside the public scope")]
    NonPublicRepository,
    #[error("GitHub redirected the request")]
    Redirect,
    #[error("GitHub response exceeds the size limit")]
    ResponseTooLarge,
    #[error("GitHub response was invalid or inconsistent")]
    MalformedResponse,
    #[error("GitHub request failed")]
    Upstream,
    #[error("scan request budget exhausted")]
    RequestBudget,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum IngestionStatus {
    Complete,
    Partial,
    Unsupported,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileKind {
    CargoLock,
    NpmLock,
    CargoManifest,
    NpmManifest,
}

#[derive(Serialize)]
pub struct DependencyFile {
    pub path: String,
    pub kind: FileKind,
    pub blob: ObjectId,
    pub size: usize,
    #[serde(skip)]
    pub(crate) bytes: Arc<[u8]>,
}

impl DependencyFile {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Build a retained dependency file from immutable bytes.
    pub fn new(
        path: impl Into<String>,
        kind: FileKind,
        blob: ObjectId,
        size: usize,
        bytes: Arc<[u8]>,
    ) -> Self {
        Self {
            path: path.into(),
            kind,
            blob,
            size,
            bytes,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum IssueKind {
    TruncatedTree,
    TreeEntryLimit,
    InvalidPath,
    UnsupportedEntry,
    InvalidBlob,
    BlobLimit,
    ByteLimit,
    Request(Error),
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Issue {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(flatten)]
    pub kind: IssueKind,
}

#[derive(Serialize)]
pub struct Ingestion {
    pub repository: String,
    pub commit: ObjectId,
    pub tree: ObjectId,
    pub status: IngestionStatus,
    pub files: Vec<DependencyFile>,
    pub issues: Vec<Issue>,
    pub omitted_issues: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_canonical_url_and_normalizes_hex() {
        let request = RepoRequest::parse(
            "https://GitHub.com/Owner-1/repo_name.v2",
            Some("ABCDEFABCDEFABCDEFABCDEFABCDEFABCDEFABCD"),
        )
        .unwrap();
        assert_eq!(request.owner, "Owner-1");
        assert_eq!(request.name, "repo_name.v2");
        assert_eq!(
            request.commit.unwrap().as_str(),
            "abcdefabcdefabcdefabcdefabcdefabcdefabcd",
        );
    }

    #[test]
    fn rejects_noncanonical_authorities_and_paths() {
        for url in [
            "http://github.com/org/repo",
            "https://github.com.example.org/org/repo",
            "https://127.0.0.1/org/repo",
            "https://[::1]/org/repo",
            "https://github.com:443/org/repo",
            "https://user@github.com/org/repo",
            "https://github.com/org/repo?ref=main",
            "https://github.com/org/repo#fragment",
            "https://github.com/org/../repo",
            "https://github.com/org/%72epo",
            "https://github.com/org/repo/",
            "https://github.com/org/repo.git",
            "https://github.com/org/repo\\extra",
            "https://github.com/org/repo\n",
        ] {
            assert_eq!(RepoRequest::parse(url, None), Err(Error::InvalidRepository));
        }
    }

    #[test]
    fn rejects_non_object_commit_references() {
        for value in [
            "main",
            "",
            "1234567",
            "z123456789012345678901234567890123456789",
        ] {
            assert_eq!(
                RepoRequest::parse("https://github.com/org/repo", Some(value)),
                Err(Error::InvalidCommit),
            );
        }
    }
}
