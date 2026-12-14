//! Registry-aware advisory matching with a transport-independent provider boundary.

mod matching;
pub(crate) use matching::eligible_query;
mod ranges;

#[cfg(feature = "osv")]
mod osv;
#[cfg(feature = "osv")]
pub use osv::Osv;

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::{Ecosystem, ParseReport};

pub use matching::Matcher;

const MAX_BATCH: usize = 32;
const MAX_PAGE_TOKEN_BYTES: usize = 1024;
const MAX_RESPONSE_BYTES: usize = 1024 * 1024;

/// A caller-supplied identity for a single parsed lockfile in the input snapshot.
pub struct AdvisoryInput<'a> {
    pub lockfile: &'a str,
    pub report: &'a ParseReport,
}

/// Trusted corroboration of public npm coordinates for the inputs being scanned.
/// Populate from curated public evidence and known registry configuration outside scanned files.
pub type PublicNpm = BTreeSet<(String, String)>;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct PackageQuery {
    ecosystem: Ecosystem,
    name: String,
    version: String,
}

impl PackageQuery {
    /// Build a query for a package coordinate.
    pub fn new(ecosystem: Ecosystem, name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            ecosystem,
            name: name.into(),
            version: version.into(),
        }
    }

    pub fn ecosystem(&self) -> Ecosystem {
        self.ecosystem
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &str {
        &self.version
    }
}

#[derive(Debug, Clone)]
pub struct PageQuery {
    pub package: PackageQuery,
    pub page_token: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct AdvisoryRef {
    pub id: String,
    pub modified: String,
}

impl AdvisoryRef {
    fn normalized(mut self) -> Result<Self, ProviderError> {
        if !valid_id(&self.id) {
            return Err(ProviderError::Malformed);
        }
        self.modified = parse_timestamp(&self.modified)?.to_string();
        Ok(self)
    }
}

#[derive(Debug, Default, Clone)]
pub struct QueryPage {
    pub advisories: Vec<AdvisoryRef>,
    pub next_page_token: Option<String>,
}

pub trait IntelligenceProvider {
    fn source(&self) -> &'static str;

    fn query_page(
        &self,
        queries: &[PageQuery],
    ) -> impl Future<Output = Result<Vec<QueryPage>, ProviderError>> + Send;

    fn advisory(
        &self,
        reference: &AdvisoryRef,
    ) -> impl Future<Output = Result<AdvisoryRecord, ProviderError>> + Send;
}

#[derive(Debug, Clone, Copy, Serialize, Error, PartialEq, Eq, PartialOrd, Ord)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProviderError {
    #[error("advisory provider rate limited requests")]
    RateLimited { retry_after_seconds: Option<u64> },
    #[error("advisory provider timed out")]
    Timeout,
    #[error("advisory response was malformed")]
    Malformed,
    #[error("advisory response exceeded its byte limit")]
    ResponseTooLarge,
    #[error("advisory provider failed")]
    Unavailable,
    #[error("advisory record was not found")]
    NotFound,
    #[error("advisory request or response budget exhausted")]
    Budget,
    #[error("advisory provider attempted a redirect")]
    Redirect,
}

#[derive(Debug, Clone)]
pub struct AdvisoryRecord {
    advisory: Arc<Advisory>,
    sha256: String,
    size: usize,
}

impl AdvisoryRecord {
    /// Decode a full OSV record and fingerprint the exact evidence bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, ProviderError> {
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(ProviderError::ResponseTooLarge);
        }
        let mut advisory: Advisory =
            serde_json::from_slice(bytes).map_err(|_| ProviderError::Malformed)?;
        if !valid_id(&advisory.id)
            || advisory.aliases.len() > 128
            || advisory.aliases.iter().any(|alias| !valid_id(alias))
            || advisory.affected.len() > 128
        {
            return Err(ProviderError::Malformed);
        }
        advisory.modified = parse_timestamp(&advisory.modified)?.to_string();
        for date in [&mut advisory.published, &mut advisory.withdrawn]
            .into_iter()
            .flatten()
        {
            *date = parse_timestamp(date)?.to_string();
        }
        advisory.aliases.sort_unstable();
        advisory.aliases.dedup();
        let mut sha256 = String::with_capacity(64);
        for byte in Sha256::digest(bytes) {
            use std::fmt::Write as _;
            write!(sha256, "{byte:02x}").expect("writing to a string succeeds");
        }
        Ok(Self {
            advisory: Arc::new(advisory),
            sha256,
            size: bytes.len(),
        })
    }

    pub fn reference(&self) -> AdvisoryRef {
        AdvisoryRef {
            id: self.advisory.id.clone(),
            modified: self.advisory.modified.clone(),
        }
    }
}

fn valid_id(id: &str) -> bool {
    id.len() <= 128
        && id.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && id.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b',' | b'+' | b':')
        })
}

fn parse_timestamp(value: &str) -> Result<Timestamp, ProviderError> {
    if value.len() > 64 {
        return Err(ProviderError::Malformed);
    }
    value.parse().map_err(|_| ProviderError::Malformed)
}

#[derive(Debug, Deserialize)]
struct Advisory {
    id: String,
    modified: String,
    published: Option<String>,
    withdrawn: Option<String>,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    affected: Vec<Affected>,
}

#[derive(Debug, Deserialize)]
struct Affected {
    package: Option<OsvPackage>,
    #[serde(default)]
    versions: Vec<String>,
    #[serde(default)]
    ranges: Vec<Range>,
}

#[derive(Debug, Deserialize)]
struct OsvPackage {
    ecosystem: String,
    name: String,
}

#[derive(Debug, Deserialize)]
struct Range {
    #[serde(rename = "type")]
    kind: String,
    events: Vec<Event>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    introduced: Option<String>,
    fixed: Option<String>,
    last_affected: Option<String>,
    limit: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AdvisoryReport {
    pub provider: &'static str,
    pub packages: Vec<PackageCoverage>,
    pub input_incomplete: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct PackageCoverage {
    pub status: CoverageStatus,
    pub query: Option<PackageQuery>,
    pub package: Option<PackageQuery>,
    pub locations: Vec<Occurrence>,
    pub skip_reason: Option<SkipReason>,
    pub problems: BTreeSet<CoverageProblem>,
    pub withdrawn: Vec<AdvisoryRef>,
    pub findings: Vec<Finding>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Occurrence {
    pub lockfile: String,
    pub package_id: String,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CoverageStatus {
    Queried,
    Skipped,
    Incomplete,
    Failed,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    IneligibleOrigin,
    UnverifiedOrigin,
    UncertainIdentity,
    UncertainVersion,
    Budget,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(tag = "kind", content = "detail", rename_all = "snake_case")]
pub enum CoverageProblem {
    Query(ProviderError),
    Record { id: String, error: ProviderError },
    RevisionMismatch(String),
    UnevaluableRecord(String),
    AliasDisagreement(String),
    EvaluationLimit,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Finding {
    pub category: FindingCategory,
    pub id: String,
    pub aliases: Vec<String>,
    pub records: Vec<RecordEvidence>,
    pub fixed_versions: Vec<String>,
}

/// Published record class, independent of match coverage and any severity claim.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum FindingCategory {
    Vulnerability,
    PublishedMalware,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct RecordEvidence {
    pub id: String,
    pub modified: String,
    pub published: Option<String>,
    pub aliases: Vec<String>,
    pub sha256: String,
    pub affected_by: Vec<AffectedBy>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AffectedBy {
    ListedVersion {
        version: String,
    },
    Range {
        range_type: String,
        introduced: String,
        boundary: Option<Boundary>,
        limit: Option<String>,
    },
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Boundary {
    Fixed { version: String },
    LastAffected { version: String },
}
