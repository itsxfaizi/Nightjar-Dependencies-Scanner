mod http;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Client, Url};
use serde::Deserialize;
use sha1::{Digest, Sha1};
use tokio::sync::Semaphore;

use crate::{
    DependencyFile, Error, FileKind, Ingestion, IngestionStatus, Issue, IssueKind, ObjectId,
    RepoRequest,
};
use http::Requests;

const MIB: usize = 1024 * 1024;
const MAX_METADATA_BYTES: usize = 256 * 1024;
const MAX_TREE_BYTES: usize = 8 * MIB;
const MAX_TREE_ENTRIES: usize = 50_000;
const MAX_BLOB_JSON_BYTES: usize = 3 * MIB;
const MAX_BLOB_BYTES: usize = 2 * MIB;
const MAX_TOTAL_BYTES: usize = 8 * MIB;
const MAX_BLOBS: usize = 8;
const MAX_ISSUES: usize = 64;
static SCAN_SLOTS: OnceLock<Arc<Semaphore>> = OnceLock::new();

/// Unauthenticated, fixed-origin GitHub ingestion. Clones share connection pools.
#[derive(Clone)]
pub struct GitHub {
    client: Client,
    origin: Url,
    slots: Arc<Semaphore>,
}

impl GitHub {
    pub fn new() -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: http::client(true)?,
            origin: Url::parse("https://api.github.com").expect("valid fixed API origin"),
            slots: SCAN_SLOTS
                .get_or_init(|| Arc::new(Semaphore::new(4)))
                .clone(),
        })
    }

    #[tracing::instrument(skip_all)]
    pub async fn ingest(&self, request: RepoRequest) -> Result<Ingestion, Error> {
        let _permit = self.slots.try_acquire().map_err(|_| Error::Busy)?;
        let mut requests = Requests::new(&self.client);
        let root = endpoint(&self.origin, &["repos", &request.owner, &request.name]);
        let repo: Repo = requests.get(root.clone(), MAX_METADATA_BYTES).await?;
        if repo.private || repo.visibility != "public" {
            return Err(Error::NonPublicRepository);
        }
        let expected = format!("{}/{}", request.owner, request.name);
        if !repo.full_name.eq_ignore_ascii_case(&expected) {
            return Err(Error::MalformedResponse);
        }
        let commit_id = match request.commit {
            Some(commit) => commit,
            None => {
                let branch = repo.default_branch.ok_or(Error::MalformedResponse)?;
                if !valid_branch(&branch) {
                    return Err(Error::MalformedResponse);
                }
                let path: Vec<_> = ["git", "ref", "heads"]
                    .into_iter()
                    .chain(branch.split('/'))
                    .collect();
                let reference: Reference = requests
                    .get(endpoint(&root, &path), MAX_METADATA_BYTES)
                    .await?;
                if reference.name != format!("refs/heads/{branch}")
                    || reference.object.kind != "commit"
                {
                    return Err(Error::MalformedResponse);
                }
                reference.object.sha
            }
        };

        let commit: Commit = requests
            .get(
                endpoint(&root, &["git", "commits", commit_id.as_str()]),
                MAX_METADATA_BYTES,
            )
            .await?;
        if commit.sha != commit_id {
            return Err(Error::MalformedResponse);
        }
        let tree_id = commit.tree.sha;
        let mut url = endpoint(&root, &["git", "trees", tree_id.as_str()]);
        url.query_pairs_mut().append_pair("recursive", "1");
        let tree: Tree = requests.get(url, MAX_TREE_BYTES).await?;
        if tree.sha != tree_id {
            return Err(Error::MalformedResponse);
        }

        let mut inputs = Inputs::default();
        let (locks, manifests) = select(&tree, &mut inputs.diagnostics)?;
        let mut context_paths = BTreeSet::new();
        // Sequential fetches keep budget decisions ordered and use one request slot per scan.
        for (path, candidate) in locks {
            if inputs.fetch(&root, &mut requests, path, candidate).await {
                context_paths.insert(companion_manifest(path, candidate.kind));
            }
        }
        for path in context_paths {
            if let Some(candidate) = manifests.get(path.as_str()) {
                inputs.fetch(&root, &mut requests, &path, *candidate).await;
            }
        }

        let status = match (
            inputs.files.is_empty(),
            inputs.diagnostics.has_failure,
            inputs.diagnostics.issues.is_empty(),
        ) {
            (true, true, _) => IngestionStatus::Failed,
            (true, false, _) => IngestionStatus::Unsupported,
            (false, _, true) => IngestionStatus::Complete,
            (false, _, false) => IngestionStatus::Partial,
        };
        inputs
            .files
            .sort_unstable_by(|left, right| left.path.cmp(&right.path));
        tracing::debug!(
            ?status,
            files = inputs.files.len(),
            omitted_issues = inputs.diagnostics.omitted,
            "ingestion finished"
        );

        Ok(Ingestion {
            repository: format!("https://github.com/{}", repo.full_name),
            commit: commit_id,
            tree: tree_id,
            status,
            files: inputs.files,
            issues: inputs.diagnostics.issues,
            omitted_issues: inputs.diagnostics.omitted,
        })
    }
}

fn endpoint(base: &Url, path: &[&str]) -> Url {
    let mut url = base.clone();
    url.path_segments_mut()
        .expect("API is a hierarchical URL")
        .pop_if_empty()
        .extend(path.iter().copied());
    url
}

fn valid_branch(branch: &str) -> bool {
    !branch.is_empty()
        && branch.len() <= 1024
        && !branch.contains("..")
        && !branch.contains("@{")
        && !branch.ends_with('.')
        && branch.split('/').all(|segment| {
            !segment.is_empty() && !segment.starts_with('.') && !segment.ends_with(".lock")
        })
        && !branch.bytes().any(|byte| {
            byte.is_ascii_control()
                || matches!(byte, b' ' | b'~' | b'^' | b':' | b'?' | b'*' | b'[' | b'\\')
        })
}

#[derive(Deserialize)]
struct Repo {
    full_name: String,
    private: bool,
    visibility: String,
    default_branch: Option<String>,
}

#[derive(Deserialize)]
struct Reference {
    #[serde(rename = "ref")]
    name: String,
    object: ReferenceObject,
}

#[derive(Deserialize)]
struct ReferenceObject {
    #[serde(rename = "type")]
    kind: String,
    sha: ObjectId,
}

#[derive(Deserialize)]
struct Commit {
    sha: ObjectId,
    tree: GitObject,
}

#[derive(Deserialize)]
struct GitObject {
    sha: ObjectId,
}

#[derive(Deserialize)]
struct Tree {
    sha: ObjectId,
    truncated: bool,
    tree: Vec<TreeEntry>,
}

#[derive(Deserialize)]
struct TreeEntry {
    path: String,
    mode: String,
    #[serde(rename = "type")]
    kind: String,
    sha: ObjectId,
    size: Option<usize>,
}

#[derive(Clone, Copy)]
struct Candidate<'a> {
    kind: FileKind,
    entry: &'a TreeEntry,
}

type Candidates<'a> = BTreeMap<&'a str, Candidate<'a>>;

fn select<'a>(
    tree: &'a Tree,
    diagnostics: &mut Diagnostics,
) -> Result<(Candidates<'a>, Candidates<'a>), Error> {
    if tree.truncated {
        diagnostics.record(None, IssueKind::TruncatedTree);
    }
    if tree.tree.len() > MAX_TREE_ENTRIES {
        diagnostics.record(None, IssueKind::TreeEntryLimit);
    }

    let mut locks = BTreeMap::new();
    let mut manifests = BTreeMap::new();
    // Sort by path before applying the limit, so upstream order cannot affect coverage.
    let mut entries: Vec<_> = tree.tree.iter().collect();
    entries.sort_unstable_by(|left, right| left.path.cmp(&right.path));
    for entry in entries.into_iter().take(MAX_TREE_ENTRIES) {
        let path = entry.path.as_str();
        let basename = path
            .rsplit('/')
            .next()
            .expect("split yields at least one item");
        let (kind, candidates) = match basename {
            "Cargo.lock" => (FileKind::CargoLock, &mut locks),
            "package-lock.json" => (FileKind::NpmLock, &mut locks),
            "Cargo.toml" => (FileKind::CargoManifest, &mut manifests),
            "package.json" => (FileKind::NpmManifest, &mut manifests),
            _ => continue,
        };
        if path.len() > 4096
            || path
                .bytes()
                .any(|byte| byte.is_ascii_control() || byte == b'\\')
            || path
                .split('/')
                .any(|segment| matches!(segment, "" | "." | ".."))
        {
            if matches!(kind, FileKind::CargoLock | FileKind::NpmLock) {
                diagnostics.record(None, IssueKind::InvalidPath);
            }
            continue;
        }
        if path
            .split('/')
            .any(|segment| matches!(segment, ".git" | "node_modules" | "target"))
        {
            continue;
        }
        if candidates.insert(path, Candidate { entry, kind }).is_some() {
            return Err(Error::MalformedResponse);
        }
    }
    Ok((locks, manifests))
}

fn companion_manifest(path: &str, kind: FileKind) -> String {
    let name = match kind {
        FileKind::CargoLock => "Cargo.toml",
        FileKind::NpmLock => "package.json",
        _ => unreachable!("only retained lockfiles select manifests"),
    };
    match path.rsplit_once('/') {
        Some((directory, _)) => format!("{directory}/{name}"),
        None => name.to_owned(),
    }
}

#[derive(Default)]
struct Diagnostics {
    issues: Vec<Issue>,
    omitted: usize,
    has_failure: bool,
}

impl Diagnostics {
    fn record(&mut self, path: Option<&str>, kind: IssueKind) {
        self.has_failure |= kind != IssueKind::UnsupportedEntry;
        if self.issues.len() == MAX_ISSUES {
            self.omitted += 1;
        } else {
            self.issues.push(Issue {
                path: path.map(str::to_owned),
                kind,
            });
        }
    }
}

#[derive(Default)]
struct Inputs {
    files: Vec<DependencyFile>,
    diagnostics: Diagnostics,
    total_bytes: usize,
    blobs: HashMap<ObjectId, Result<Arc<[u8]>, IssueKind>>,
    stopped: Option<Error>,
}

impl Inputs {
    async fn fetch(
        &mut self,
        root: &Url,
        requests: &mut Requests<'_>,
        path: &str,
        candidate: Candidate<'_>,
    ) -> bool {
        match self.fetch_blob(root, requests, candidate.entry).await {
            Ok(bytes) => {
                self.files.push(DependencyFile {
                    path: path.to_owned(),
                    kind: candidate.kind,
                    blob: candidate.entry.sha.clone(),
                    size: bytes.len(),
                    bytes,
                });
                true
            }
            Err(kind) => {
                if let IssueKind::Request(
                    error @ (Error::RateLimited { .. } | Error::RequestBudget | Error::Timeout),
                ) = &kind
                {
                    self.stopped = Some(error.clone());
                }
                self.diagnostics.record(Some(path), kind);
                false
            }
        }
    }

    async fn fetch_blob(
        &mut self,
        root: &Url,
        requests: &mut Requests<'_>,
        entry: &TreeEntry,
    ) -> Result<Arc<[u8]>, IssueKind> {
        if entry.kind != "blob" || !matches!(entry.mode.as_str(), "100644" | "100755") {
            return Err(IssueKind::UnsupportedEntry);
        }
        let size = entry.size.ok_or(IssueKind::InvalidBlob)?;
        if size > MAX_BLOB_BYTES {
            return Err(IssueKind::ByteLimit);
        }
        if let Some(cached) = self.blobs.get(&entry.sha) {
            return cached.clone().and_then(|bytes| {
                (bytes.len() == size)
                    .then_some(bytes)
                    .ok_or(IssueKind::InvalidBlob)
            });
        }
        if let Some(error) = &self.stopped {
            return Err(IssueKind::Request(error.clone()));
        }
        if self.blobs.len() >= MAX_BLOBS {
            return Err(IssueKind::BlobLimit);
        }
        if size > MAX_TOTAL_BYTES - self.total_bytes {
            return Err(IssueKind::ByteLimit);
        }
        let url = endpoint(root, &["git", "blobs", entry.sha.as_str()]);
        let result = requests
            .get::<Blob>(url, MAX_BLOB_JSON_BYTES)
            .await
            .map_err(IssueKind::Request)
            .and_then(|blob| blob.verify(&entry.sha, size));
        if let Ok(bytes) = &result {
            self.total_bytes += bytes.len();
        }
        self.blobs.insert(entry.sha.clone(), result.clone());
        result
    }
}

#[derive(Deserialize)]
struct Blob {
    sha: ObjectId,
    size: usize,
    encoding: String,
    content: String,
}

impl Blob {
    fn verify(self, expected: &ObjectId, size: usize) -> Result<Arc<[u8]>, IssueKind> {
        if &self.sha != expected || self.size != size || self.encoding != "base64" {
            return Err(IssueKind::InvalidBlob);
        }
        let mut encoded = self.content.into_bytes();
        encoded.retain(|byte| !matches!(byte, b'\n' | b'\r'));
        if encoded.len() != size.div_ceil(3) * 4 {
            return Err(IssueKind::InvalidBlob);
        }
        let bytes = STANDARD
            .decode(encoded)
            .map_err(|_| IssueKind::InvalidBlob)?;
        if bytes.len() != size || blob_id(&bytes) != expected.as_str() {
            return Err(IssueKind::InvalidBlob);
        }
        Ok(bytes.into())
    }
}

fn blob_id(bytes: &[u8]) -> String {
    let mut digest = Sha1::new();
    digest.update(format!("blob {}\0", bytes.len()));
    digest.update(bytes);
    let mut hex = String::with_capacity(40);
    for byte in digest.finalize() {
        use std::fmt::Write as _;
        write!(hex, "{byte:02x}").expect("writing to a string succeeds");
    }
    hex
}
