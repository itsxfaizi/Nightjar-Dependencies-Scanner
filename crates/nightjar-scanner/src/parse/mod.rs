mod cargo;
mod npm;

use std::collections::BTreeMap;

use packageurl::PackageUrl;
use serde::Serialize;

const MAX_INPUT_BYTES: usize = 2 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 8 * 1024 * 1024;
const MAX_MANIFESTS: usize = 8;
const MAX_PACKAGES: usize = 25_000;
const MAX_RELATIONSHIPS: usize = 100_000;
const MAX_ISSUES: usize = 64;

/// A manifest from the same immutable snapshot, scoped to this lockfile by the caller.
#[derive(Clone, Copy)]
pub struct ManifestInput<'a> {
    pub path: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Ecosystem {
    Cargo,
    Npm,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ParseStatus {
    Valid,
    Partial,
    Malformed,
    Unsupported,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ParseReport {
    pub ecosystem: Ecosystem,
    pub status: ParseStatus,
    pub version: Option<u64>,
    pub packages: Vec<Package>,
    pub manifests: Vec<ManifestContext>,
    pub issues: Vec<ParseIssue>,
    pub omitted_issues: usize,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct Package {
    /// Identity within the parsed lockfile, used by relationship targets.
    pub id: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub source: Source,
    pub purl: Option<String>,
    pub integrity: Option<String>,
    pub install_name: Option<String>,
    pub optional: Option<bool>,
    pub development: Option<bool>,
    pub dev_optional: Option<bool>,
    pub bundled: Option<bool>,
    pub link_target: Option<String>,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct Source {
    pub kind: SourceKind,
    pub reference: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    CratesIo,
    NpmRegistry,
    Registry,
    Git,
    Local,
    Remote,
    #[default]
    Unknown,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Dependency {
    pub name: String,
    pub package: Option<String>,
    pub requirement: Option<String>,
    pub kind: DependencyKind,
    pub optional: Option<bool>,
    pub condition: Option<String>,
    pub target: Option<String>,
    pub source: Option<String>,
}

#[derive(Debug, Default, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum DependencyKind {
    #[default]
    Locked,
    Replacement,
    Normal,
    Development,
    Build,
    Optional,
    Peer,
    Workspace,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct ManifestContext {
    pub path: String,
    pub name: Option<String>,
    pub version: Option<String>,
    pub workspace: Option<WorkspaceContext>,
    pub workspace_path: Option<String>,
    pub version_inherited: bool,
    pub dependencies: Vec<Dependency>,
}

#[derive(Debug, Default, Clone, Serialize, PartialEq, Eq)]
pub struct WorkspaceContext {
    pub members: Vec<String>,
    pub exclude: Vec<String>,
    pub default_members: Vec<String>,
    pub package_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ParseIssue {
    pub kind: ParseIssueKind,
    pub subject: Option<String>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ParseIssueKind {
    MalformedDocument,
    UnsupportedVersion,
    InputLimit,
    PackageLimit,
    RelationshipLimit,
    MalformedPackage,
    MalformedManifest,
    UnknownOrigin,
    UnresolvedDependency,
    AmbiguousIdentity,
}

/// Parse bounded lockfile and manifest bytes without reading the filesystem or using the network.
pub fn parse_lockfile(
    ecosystem: Ecosystem,
    bytes: &[u8],
    manifests: &[ManifestInput<'_>],
) -> ParseReport {
    let mut out = Output {
        report: ParseReport {
            ecosystem,
            status: ParseStatus::Valid,
            version: None,
            packages: Vec::new(),
            manifests: Vec::new(),
            issues: Vec::new(),
            omitted_issues: 0,
        },
        relationships: 0,
        relationship_limit_recorded: false,
    };
    if bytes.len() > MAX_INPUT_BYTES {
        out.issue(ParseIssueKind::InputLimit, None);
        return out.report;
    }
    let manifests = bounded_manifests(ecosystem, manifests, bytes.len(), &mut out);
    match ecosystem {
        Ecosystem::Cargo => cargo::parse(bytes, &manifests, &mut out),
        Ecosystem::Npm => npm::parse(bytes, &manifests, &mut out),
    }
    out.finish()
}

fn bounded_manifests<'a>(
    ecosystem: Ecosystem,
    manifests: &[ManifestInput<'a>],
    mut total: usize,
    out: &mut Output,
) -> Vec<ManifestInput<'a>> {
    if manifests.len() > MAX_MANIFESTS {
        out.issue(ParseIssueKind::InputLimit, None);
        return Vec::new();
    }
    let basename = match ecosystem {
        Ecosystem::Cargo => "Cargo.toml",
        Ecosystem::Npm => "package.json",
    };
    let mut by_path = BTreeMap::<&str, Option<ManifestInput<'a>>>::new();
    for &manifest in manifests {
        if !valid_location(manifest.path) || manifest.path.rsplit('/').next() != Some(basename) {
            out.issue(ParseIssueKind::MalformedManifest, None);
            continue;
        }
        by_path
            .entry(manifest.path)
            .and_modify(|value| *value = None)
            .or_insert(Some(manifest));
    }

    let mut accepted = Vec::new();
    for (path, entry) in by_path {
        let Some(manifest) = entry else {
            out.issue(ParseIssueKind::MalformedManifest, Some(path));
            continue;
        };
        if manifest.bytes.len() > MAX_INPUT_BYTES || total + manifest.bytes.len() > MAX_TOTAL_BYTES
        {
            out.issue(ParseIssueKind::InputLimit, Some(path));
            continue;
        }
        total += manifest.bytes.len();
        accepted.push(manifest);
    }
    accepted
}

struct Output {
    report: ParseReport,
    relationships: usize,
    relationship_limit_recorded: bool,
}

impl Output {
    fn version(&mut self, version: u64, allowed: &[u64]) -> bool {
        self.report.version = Some(version);
        if allowed.contains(&version) {
            return true;
        }
        self.issue(ParseIssueKind::UnsupportedVersion, None);
        self.report.status = ParseStatus::Unsupported;
        false
    }

    fn malformed(&mut self) {
        self.issue(ParseIssueKind::MalformedDocument, None);
        self.report.status = ParseStatus::Malformed;
    }

    fn issue(&mut self, kind: ParseIssueKind, subject: Option<&str>) {
        if self.report.status == ParseStatus::Valid {
            self.report.status = ParseStatus::Partial;
        }
        if self.report.issues.len() == MAX_ISSUES {
            self.report.omitted_issues += 1;
            if kind != ParseIssueKind::RelationshipLimit {
                return;
            }
            self.report.issues.pop();
        }
        self.report.issues.push(ParseIssue {
            kind,
            subject: subject.map(|value| value.chars().take(256).collect()),
        });
    }

    fn edge(&mut self, edges: &mut Vec<Dependency>, dependency: Dependency) -> bool {
        if self.relationship_limit_reached() {
            return false;
        }
        self.relationships += 1;
        edges.push(dependency);
        true
    }

    fn relationship_limit_reached(&mut self) -> bool {
        if self.relationships < MAX_RELATIONSHIPS {
            return false;
        }
        if !self.relationship_limit_recorded {
            self.issue(ParseIssueKind::RelationshipLimit, None);
            self.relationship_limit_recorded = true;
        }
        true
    }

    fn finish(mut self) -> ParseReport {
        self.report
            .packages
            .sort_unstable_by(|left, right| left.id.cmp(&right.id));
        for package in &mut self.report.packages {
            package.dependencies.sort_unstable();
        }
        self.report
            .manifests
            .sort_unstable_by(|left, right| left.path.cmp(&right.path));
        for manifest in &mut self.report.manifests {
            manifest.dependencies.sort_unstable();
        }
        self.report
    }
}

fn version(value: &str) -> Option<String> {
    semver::Version::parse(value)
        .ok()
        .map(|version| version.to_string())
}

fn valid_location(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= 1024
        && !path
            .bytes()
            .any(|byte| byte.is_ascii_control() || matches!(byte, b'\\' | b':'))
        && path.split('/').take(129).count() <= 128
        && path.split('/').all(|part| !matches!(part, "" | "." | ".."))
}

fn purl(ecosystem: Ecosystem, name: &str, version: &str) -> Option<String> {
    let (kind, namespace, name) = match ecosystem {
        Ecosystem::Cargo => ("cargo", None, name),
        Ecosystem::Npm => match name.split_once('/') {
            Some((namespace, name)) => ("npm", Some(namespace), name),
            None => ("npm", None, name),
        },
    };
    let mut package = PackageUrl::new(kind, name).ok()?;
    if let Some(namespace) = namespace {
        package.with_namespace(namespace).ok()?;
    }
    package.with_version(version).ok()?;
    Some(package.to_string())
}
