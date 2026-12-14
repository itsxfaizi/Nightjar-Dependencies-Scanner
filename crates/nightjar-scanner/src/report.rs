//! Bounded report assembly over immutable ingestion and scanner results.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Write};

use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::advisory::{AdvisoryReport, CoverageStatus, PublicNpm};
use crate::graph::{GraphInput, GraphReport, build_graph};
use crate::{Ecosystem, FileKind, Ingestion, IngestionStatus, ParseReport, ParseStatus};

const MAX_LOCKFILES: usize = 64;
const MAX_OCCURRENCES: usize = 25_000;
const MAX_REPORT_BYTES: usize = 32 * 1024 * 1024;

/// The parser result and the same-commit manifest paths used to produce it.
pub struct Lockfile<'a> {
    pub path: &'a str,
    pub parsed: &'a ParseReport,
    pub manifests: &'a [&'a str],
}

/// Snapshot identifier is caller-supplied provenance, not verified by this API.
pub struct Intelligence<'a> {
    pub snapshot: &'a str,
    pub result: &'a AdvisoryReport,
    pub public_npm: &'a PublicNpm,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum ReportError {
    #[error("report inputs do not identify the same lockfiles and occurrences")]
    InconsistentInputs,
    #[error("report input or output exceeds its limit")]
    Limit,
    #[error("invalid intelligence snapshot identifier")]
    InvalidSnapshot,
    #[error("could not serialize report")]
    Serialization,
}

#[derive(Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    Complete,
    Partial,
    Unsupported,
    Failed,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum IntelligenceCoverage<'a> {
    Available {
        snapshot: &'a str,
        snapshot_provenance: &'static str,
        evidence_sha256: String,
        result: AdvisoryReport,
    },
    Unavailable,
}

#[derive(Serialize)]
struct LockfileEvidence<'a> {
    path: &'a str,
    blob: &'a crate::ObjectId,
    parsed: &'a ParseReport,
}

#[derive(Serialize)]
struct IngestionView<'a> {
    repository: &'a str,
    commit: &'a crate::ObjectId,
    tree: &'a crate::ObjectId,
    status: IngestionStatus,
    files: Vec<&'a crate::DependencyFile>,
    issues: Vec<&'a crate::Issue>,
    omitted_issues: usize,
}

#[derive(Serialize)]
struct ReportData<'a> {
    schema_version: u32,
    scanner_version: &'static str,
    status: ReportStatus,
    ingestion: IngestionView<'a>,
    lockfiles: Vec<LockfileEvidence<'a>>,
    intelligence: IntelligenceCoverage<'a>,
    graph: Option<GraphReport>,
    heuristics: &'static str,
    severity: &'static str,
    confidence: &'static str,
    runtime_reachability: &'static str,
}

/// Report serialization is available only through the bounded JSON method.
///
/// ```compile_fail
/// fn bypass(report: &nightjar_scanner::report::Report<'_>) {
///     let _ = serde_json::to_vec(report);
/// }
/// ```
pub struct Report<'a>(ReportData<'a>);

/// Assemble a report. Intelligence and snapshot identity remain trusted caller inputs.
/// Parser output is checked against the retained blob and selected manifest bytes.
pub fn assemble<'a>(
    ingestion: &'a Ingestion,
    lockfiles: &[Lockfile<'a>],
    intelligence: Option<Intelligence<'a>>,
) -> Result<Report<'a>, ReportError> {
    if lockfiles.len() > MAX_LOCKFILES || ingestion.files.len() > 64 {
        return Err(ReportError::Limit);
    }
    let mut input_bound = Fingerprint {
        hash: Sha256::new(),
        bytes: 0,
    };
    serde_json::to_writer(&mut input_bound, ingestion).map_err(|e| {
        if e.is_io() {
            ReportError::Limit
        } else {
            ReportError::Serialization
        }
    })?;
    let mut files = BTreeMap::new();
    let mut all_paths = BTreeSet::new();
    for file in &ingestion.files {
        if !all_paths.insert(file.path.as_str()) {
            return Err(ReportError::InconsistentInputs);
        }
        let ecosystem = match file.kind {
            FileKind::CargoLock => Some(Ecosystem::Cargo),
            FileKind::NpmLock => Some(Ecosystem::Npm),
            _ => None,
        };
        if let Some(ecosystem) = ecosystem
            && files
                .insert(file.path.as_str(), (file, ecosystem))
                .is_some()
        {
            return Err(ReportError::InconsistentInputs);
        }
    }
    let mut parsed = BTreeMap::new();
    let mut occurrences = BTreeMap::new();
    for item in lockfiles {
        let Some((file, ecosystem)) = files.get(item.path) else {
            return Err(ReportError::InconsistentInputs);
        };
        if item.manifests.len() > 8 {
            return Err(ReportError::Limit);
        }
        let mut manifest_paths = BTreeSet::new();
        let mut manifests = Vec::new();
        for path in item.manifests {
            if !manifest_paths.insert(*path) {
                return Err(ReportError::InconsistentInputs);
            }
            let mut matching = ingestion.files.iter().filter(|f| {
                f.path == *path
                    && matches!(
                        (ecosystem, f.kind),
                        (Ecosystem::Cargo, FileKind::CargoManifest)
                            | (Ecosystem::Npm, FileKind::NpmManifest)
                    )
            });
            let Some(manifest) = matching.next() else {
                return Err(ReportError::InconsistentInputs);
            };
            if matching.next().is_some() {
                return Err(ReportError::InconsistentInputs);
            }
            manifests.push(crate::ManifestInput {
                path,
                bytes: manifest.bytes(),
            });
        }
        if crate::parse_lockfile(*ecosystem, file.bytes(), &manifests) != *item.parsed {
            return Err(ReportError::InconsistentInputs);
        }
        if *ecosystem != item.parsed.ecosystem || parsed.insert(item.path, item.parsed).is_some() {
            return Err(ReportError::InconsistentInputs);
        }
        for package in &item.parsed.packages {
            if occurrences.len() == MAX_OCCURRENCES {
                return Err(ReportError::Limit);
            }
            if occurrences
                .insert(
                    (item.path, package.id.as_str()),
                    (item.parsed.ecosystem, package),
                )
                .is_some()
            {
                return Err(ReportError::InconsistentInputs);
            }
        }
    }
    if files.len() != parsed.len() {
        return Err(ReportError::InconsistentInputs);
    }
    let mut partial = ingestion.status != IngestionStatus::Complete
        || parsed.values().any(|p| p.status != ParseStatus::Valid);
    let (intelligence, graph) = match intelligence {
        Some(intelligence) => {
            if intelligence.snapshot.is_empty()
                || intelligence.snapshot.len() > 512
                || intelligence.snapshot.chars().any(char::is_control)
            {
                return Err(ReportError::InvalidSnapshot);
            }
            let source = intelligence.result;
            // Bound evidence before cloning or sorting untrusted caller collections.
            let mut input_bound = Fingerprint {
                hash: Sha256::new(),
                bytes: 0,
            };
            serde_json::to_writer(&mut input_bound, source).map_err(|e| {
                if e.is_io() {
                    ReportError::Limit
                } else {
                    ReportError::Serialization
                }
            })?;
            let mut result = source.clone();
            for coverage in &mut result.packages {
                coverage.locations.sort();
                coverage.withdrawn.sort();
                for finding in &mut coverage.findings {
                    finding.aliases.sort();
                    finding.fixed_versions.sort();
                    for record in &mut finding.records {
                        record.aliases.sort();
                        record.affected_by.sort();
                    }
                    finding.records.sort_by(|a, b| {
                        (&a.id, &a.modified, &a.sha256).cmp(&(&b.id, &b.modified, &b.sha256))
                    });
                    if finding.records.windows(2).any(|w| {
                        (&w[0].id, &w[0].modified, &w[0].sha256)
                            == (&w[1].id, &w[1].modified, &w[1].sha256)
                    }) {
                        return Err(ReportError::InconsistentInputs);
                    }
                }
                coverage
                    .findings
                    .sort_by(|a, b| (&a.category, &a.id).cmp(&(&b.category, &b.id)));
                if coverage
                    .findings
                    .windows(2)
                    .any(|w| (&w[0].category, &w[0].id) == (&w[1].category, &w[1].id))
                {
                    return Err(ReportError::InconsistentInputs);
                }
            }
            result
                .packages
                .sort_by(|a, b| (&a.query, &a.locations).cmp(&(&b.query, &b.locations)));
            let mut fingerprint = Fingerprint {
                hash: Sha256::new(),
                bytes: 0,
            };
            serde_json::to_writer(&mut fingerprint, &result).map_err(|e| {
                if e.is_io() {
                    ReportError::Limit
                } else {
                    ReportError::Serialization
                }
            })?;
            let mut evidence_sha256 = String::with_capacity(64);
            for byte in fingerprint.hash.finalize() {
                use std::fmt::Write as _;
                write!(evidence_sha256, "{byte:02x}").expect("string write");
            }
            let mut seen = BTreeSet::new();
            for coverage in &result.packages {
                if coverage.locations.is_empty()
                    || (coverage.status == CoverageStatus::Skipped) != coverage.query.is_none()
                    || (coverage.status == CoverageStatus::Skipped)
                        != coverage.skip_reason.is_some()
                    || (coverage.query.is_none() && !coverage.findings.is_empty())
                    || coverage.findings.iter().any(|finding| {
                        finding.records.is_empty()
                            || finding
                                .records
                                .iter()
                                .any(|record| record.affected_by.is_empty())
                    })
                {
                    return Err(ReportError::InconsistentInputs);
                }
                partial |=
                    coverage.status != CoverageStatus::Queried || !coverage.problems.is_empty();
                for location in &coverage.locations {
                    let key = (location.lockfile.as_str(), location.package_id.as_str());
                    let Some((ecosystem, package)) = occurrences.get(&key) else {
                        return Err(ReportError::InconsistentInputs);
                    };
                    if !seen.insert(key)
                        || coverage.query.as_ref().is_some_and(|q| {
                            crate::advisory::eligible_query(
                                *ecosystem,
                                package,
                                intelligence.public_npm,
                            )
                            .as_ref()
                                != Ok(q)
                        })
                    {
                        return Err(ReportError::InconsistentInputs);
                    }
                }
            }
            if seen.len() != occurrences.len() && !result.input_incomplete {
                return Err(ReportError::InconsistentInputs);
            }
            partial |= result.input_incomplete;
            let inputs: Vec<_> = parsed
                .iter()
                .map(|(path, report)| GraphInput {
                    lockfile: path,
                    report,
                })
                .collect();
            let graph = build_graph(&inputs, &result);
            partial |= !graph.complete;
            (
                IntelligenceCoverage::Available {
                    snapshot: intelligence.snapshot,
                    snapshot_provenance: "caller_supplied",
                    evidence_sha256,
                    result,
                },
                Some(graph),
            )
        }
        None => {
            partial = true;
            (IntelligenceCoverage::Unavailable, None)
        }
    };
    let usable = parsed.values().any(|p| {
        p.status == ParseStatus::Valid
            || (p.status == ParseStatus::Partial && !p.packages.is_empty())
    });
    let has_malformed = parsed.values().any(|p| p.status == ParseStatus::Malformed);
    let status = match ingestion.status {
        IngestionStatus::Failed => ReportStatus::Failed,
        IngestionStatus::Unsupported => ReportStatus::Unsupported,
        _ if !usable && has_malformed => ReportStatus::Failed,
        _ if !usable && parsed.values().any(|p| p.status == ParseStatus::Partial) => {
            ReportStatus::Failed
        }
        _ if !usable && ingestion.status == IngestionStatus::Complete => ReportStatus::Unsupported,
        _ if !usable => ReportStatus::Failed,
        _ if partial => ReportStatus::Partial,
        _ => ReportStatus::Complete,
    };
    let lockfiles = parsed
        .into_iter()
        .map(|(path, parsed)| LockfileEvidence {
            path,
            blob: &files[path].0.blob,
            parsed,
        })
        .collect();
    let mut sorted_files: Vec<_> = ingestion.files.iter().collect();
    sorted_files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut sorted_issues: Vec<_> = ingestion.issues.iter().collect();
    sorted_issues
        .sort_by_cached_key(|issue| serde_json::to_vec(issue).expect("issue serialization"));
    let ingestion_view = IngestionView {
        repository: &ingestion.repository,
        commit: &ingestion.commit,
        tree: &ingestion.tree,
        status: ingestion.status,
        files: sorted_files,
        issues: sorted_issues,
        omitted_issues: ingestion.omitted_issues,
    };
    Ok(Report(ReportData {
        schema_version: 1,
        scanner_version: env!("CARGO_PKG_VERSION"),
        status,
        ingestion: ingestion_view,
        lockfiles,
        intelligence,
        graph,
        heuristics: "not_evaluated",
        severity: "unknown",
        confidence: "unknown",
        runtime_reachability: "unknown",
    }))
}

impl Report<'_> {
    /// Serialize to compact JSON, rejecting outputs larger than 32 MiB.
    pub fn to_json(&self) -> Result<Vec<u8>, ReportError> {
        let mut output = Limited(Vec::new());
        serde_json::to_writer(&mut output, &self.0).map_err(|error| {
            if error.is_io() {
                ReportError::Limit
            } else {
                ReportError::Serialization
            }
        })?;
        Ok(output.0)
    }
}

struct Limited(Vec<u8>);
struct Fingerprint {
    hash: Sha256,
    bytes: usize,
}
impl Write for Fingerprint {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_REPORT_BYTES - self.bytes {
            return Err(io::Error::other("evidence limit"));
        }
        self.bytes += bytes.len();
        self.hash.update(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Write for Limited {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_REPORT_BYTES - self.0.len() {
            return Err(io::Error::other("report limit"));
        }
        let required = self.0.len() + bytes.len();
        if required > self.0.capacity() {
            let target = required
                .max(self.0.capacity().saturating_mul(2))
                .min(MAX_REPORT_BYTES);
            self.0
                .try_reserve_exact(target - self.0.len())
                .map_err(|_| io::Error::other("allocation failed"))?;
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::advisory::{
        AdvisoryInput, AdvisoryRecord, AdvisoryRef, IntelligenceProvider, Matcher, PageQuery,
        ProviderError, QueryPage,
    };
    use crate::advisory::{Occurrence, PackageCoverage, PackageQuery};
    use crate::{DependencyFile, ObjectId, parse_lockfile};
    use std::sync::Arc;

    struct FrozenMal(AdvisoryRecord);
    impl IntelligenceProvider for FrozenMal {
        fn source(&self) -> &'static str {
            "pinned-openssf"
        }
        async fn query_page(&self, queries: &[PageQuery]) -> Result<Vec<QueryPage>, ProviderError> {
            Ok(queries
                .iter()
                .map(|q| QueryPage {
                    advisories: if q.package.name() == "supplychain-firewall-benchmark-hello" {
                        vec![self.0.reference()]
                    } else {
                        vec![]
                    },
                    next_page_token: None,
                })
                .collect())
        }
        async fn advisory(&self, _: &AdvisoryRef) -> Result<AdvisoryRecord, ProviderError> {
            Ok(self.0.clone())
        }
    }

    fn frozen_mal() -> FrozenMal {
        FrozenMal(
            AdvisoryRecord::decode(include_bytes!("../tests/fixtures/m05/MAL-2025-48401.json"))
                .unwrap(),
        )
    }

    fn ingestion(status: IngestionStatus) -> Ingestion {
        Ingestion {
            repository: "https://github.com/example/project".into(),
            commit: ObjectId::try_from("1".repeat(40)).unwrap(),
            tree: ObjectId::try_from("2".repeat(40)).unwrap(),
            status,
            files: vec![DependencyFile {
                path: "Cargo.lock".into(), kind: FileKind::CargoLock,
                blob: ObjectId::try_from("3".repeat(40)).unwrap(), size: 119,
                bytes: Arc::from(&b"version = 4\n[[package]]\nname = 'demo'\nversion = '1.0.0'\nsource = 'registry+https://github.com/rust-lang/crates.io-index'\n"[..]),
            }],
            issues: vec![], omitted_issues: 0,
        }
    }
    fn parsed() -> ParseReport {
        parse_lockfile(Ecosystem::Cargo, b"version = 4\n[[package]]\nname = 'demo'\nversion = '1.0.0'\nsource = 'registry+https://github.com/rust-lang/crates.io-index'\n", &[])
    }
    fn cargo_lock_packages(count: usize) -> Vec<u8> {
        let mut lock = String::from("version = 4\n");
        use std::fmt::Write as _;
        for index in 0..count {
            writeln!(
                lock,
                "[[package]]\nname = \"p{index}\"\nversion = \"1.0.0\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\""
            )
            .unwrap();
        }
        lock.into_bytes()
    }
    fn two_lock_ingestion(left: Vec<u8>, right: Vec<u8>) -> Ingestion {
        Ingestion {
            repository: "https://github.com/example/cap".into(),
            commit: ObjectId::try_from("1".repeat(40)).unwrap(),
            tree: ObjectId::try_from("2".repeat(40)).unwrap(),
            status: IngestionStatus::Complete,
            files: vec![
                DependencyFile {
                    path: "a/Cargo.lock".into(),
                    kind: FileKind::CargoLock,
                    blob: ObjectId::try_from("3".repeat(40)).unwrap(),
                    size: left.len(),
                    bytes: Arc::from(left),
                },
                DependencyFile {
                    path: "b/Cargo.lock".into(),
                    kind: FileKind::CargoLock,
                    blob: ObjectId::try_from("4".repeat(40)).unwrap(),
                    size: right.len(),
                    bytes: Arc::from(right),
                },
            ],
            issues: vec![],
            omitted_issues: 0,
        }
    }
    fn advisories(parsed: &ParseReport, status: CoverageStatus) -> AdvisoryReport {
        AdvisoryReport {
            provider: "fixture",
            input_incomplete: false,
            packages: vec![PackageCoverage {
                status,
                query: Some(PackageQuery::new(Ecosystem::Cargo, "demo", "1.0.0")),
                package: None,
                locations: vec![Occurrence {
                    lockfile: "Cargo.lock".into(),
                    package_id: parsed.packages[0].id.clone(),
                }],
                skip_reason: None,
                problems: BTreeSet::new(),
                withdrawn: vec![],
                findings: vec![],
            }],
        }
    }

    #[test]
    fn unavailable_intelligence_is_partial_and_heuristics_not_evaluated() {
        let ingest = ingestion(IngestionStatus::Complete);
        let parsed = parsed();
        let lock = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        let report = assemble(&ingest, &lock, None).unwrap();
        let first = report.to_json().unwrap();
        assert_eq!(first, report.to_json().unwrap());
        let json: serde_json::Value = serde_json::from_slice(&first).unwrap();
        assert_eq!(json["status"], "partial");
        assert_eq!(json["intelligence"]["status"], "unavailable");
        assert_eq!(json["heuristics"], "not_evaluated");
        assert_eq!(json["lockfiles"][0]["blob"], "3".repeat(40));
        assert_eq!(json["runtime_reachability"], "unknown");
    }

    #[test]
    fn bounded_writer_accepts_exact_limit_and_rejects_one_more() {
        let mut writer = Limited(Vec::new());
        let chunk = [0_u8; 8192];
        for _ in 0..MAX_REPORT_BYTES / chunk.len() {
            writer.write_all(&chunk).unwrap();
        }
        assert_eq!(writer.0.len(), MAX_REPORT_BYTES);
        assert!(writer.write_all(&[0]).is_err());
        assert!(writer.0.capacity() <= MAX_REPORT_BYTES);
    }

    #[test]
    fn oversized_blob_and_report_inputs_fail_without_clean_claim() {
        let bytes = vec![b' '; 2 * 1024 * 1024 + 1];
        let mut ingest = ingestion(IngestionStatus::Complete);
        ingest.files[0].bytes = Arc::from(bytes.as_slice());
        let parsed = parse_lockfile(Ecosystem::Cargo, &bytes, &[]);
        assert_eq!(parsed.status, ParseStatus::Partial);
        let report = assemble(
            &ingest,
            &[Lockfile {
                path: "Cargo.lock",
                parsed: &parsed,
                manifests: &[],
            }],
            None,
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&report.to_json().unwrap()).unwrap();
        assert_eq!(value["status"], "failed");
        assert_eq!(
            value["lockfiles"][0]["parsed"]["issues"][0]["kind"],
            "input_limit"
        );
        let excess: Vec<_> = (0..65)
            .map(|_| Lockfile {
                path: "Cargo.lock",
                parsed: &parsed,
                manifests: &[],
            })
            .collect();
        assert!(matches!(
            assemble(&ingest, &excess, None),
            Err(ReportError::Limit)
        ));
    }

    #[test]
    fn report_occurrence_cap_boundary_is_enforced() {
        let attempt = |left: usize, right: usize| {
            let lock_left = cargo_lock_packages(left);
            let lock_right = cargo_lock_packages(right);
            let parsed_left = parse_lockfile(Ecosystem::Cargo, &lock_left, &[]);
            let parsed_right = parse_lockfile(Ecosystem::Cargo, &lock_right, &[]);
            assert_eq!(parsed_left.status, ParseStatus::Valid);
            assert_eq!(parsed_right.status, ParseStatus::Valid);
            let ingest = two_lock_ingestion(lock_left, lock_right);
            let locks = [
                Lockfile {
                    path: "a/Cargo.lock",
                    parsed: &parsed_left,
                    manifests: &[],
                },
                Lockfile {
                    path: "b/Cargo.lock",
                    parsed: &parsed_right,
                    manifests: &[],
                },
            ];
            match assemble(&ingest, &locks, None) {
                Ok(_) => Ok(()),
                Err(error) => Err(error),
            }
        };
        assert!(attempt(12_500, 12_500).is_ok());
        assert!(matches!(attempt(12_500, 12_501), Err(ReportError::Limit)));
    }

    #[test]
    fn evidence_digest_changes_with_actual_advisory_data() {
        let ingest = ingestion(IngestionStatus::Complete);
        let parsed = parsed();
        let lock = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        let mut advisory = advisories(&parsed, CoverageStatus::Queried);
        let public = PublicNpm::new();
        let bytes = |advisory: &AdvisoryReport| {
            assemble(
                &ingest,
                &lock,
                Some(Intelligence {
                    snapshot: "unchanged-label",
                    result: advisory,
                    public_npm: &public,
                }),
            )
            .unwrap()
            .to_json()
            .unwrap()
        };
        let first: serde_json::Value = serde_json::from_slice(&bytes(&advisory)).unwrap();
        advisory.packages[0]
            .withdrawn
            .push(crate::advisory::AdvisoryRef {
                id: "TEST-1".into(),
                modified: "2025-01-01T00:00:00Z".into(),
            });
        let second: serde_json::Value = serde_json::from_slice(&bytes(&advisory)).unwrap();
        assert_ne!(
            first["intelligence"]["evidence_sha256"],
            second["intelligence"]["evidence_sha256"]
        );
        assert_eq!(
            first["intelligence"]["snapshot_provenance"],
            "caller_supplied"
        );
    }

    #[test]
    fn report_normalizes_advisory_alias_and_record_order() {
        use crate::advisory::{AffectedBy, Finding, FindingCategory, RecordEvidence};
        let ingest = ingestion(IngestionStatus::Complete);
        let parsed = parsed();
        let lock = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        let mut advisory = advisories(&parsed, CoverageStatus::Queried);
        let evidence = |id: &str| RecordEvidence {
            id: id.into(),
            modified: "2025-01-01T00:00:00Z".into(),
            published: None,
            aliases: vec!["Z".into(), "A".into()],
            sha256: "a".repeat(64),
            affected_by: vec![AffectedBy::ListedVersion {
                version: "1.0.0".into(),
            }],
        };
        advisory.packages[0].findings.push(Finding {
            category: FindingCategory::Vulnerability,
            id: "TEST-A".into(),
            aliases: vec!["Z".into(), "A".into()],
            records: vec![evidence("TEST-Z"), evidence("TEST-A")],
            fixed_versions: vec!["2.0.0".into(), "1.1.0".into()],
        });
        let public = PublicNpm::new();
        let output = |a: &AdvisoryReport| {
            assemble(
                &ingest,
                &lock,
                Some(Intelligence {
                    snapshot: "v1",
                    result: a,
                    public_npm: &public,
                }),
            )
            .unwrap()
            .to_json()
            .unwrap()
        };
        let first = output(&advisory);
        let f = &mut advisory.packages[0].findings[0];
        f.aliases.reverse();
        f.records.reverse();
        f.fixed_versions.reverse();
        for record in &mut f.records {
            record.aliases.reverse();
        }
        assert_eq!(first, output(&advisory));
        let duplicate = advisory.packages[0].findings[0].clone();
        advisory.packages[0].findings.push(duplicate);
        assert!(matches!(
            assemble(
                &ingest,
                &lock,
                Some(Intelligence {
                    snapshot: "v1",
                    result: &advisory,
                    public_npm: &public
                })
            ),
            Err(ReportError::InconsistentInputs)
        ));
    }

    #[test]
    fn equivalent_lockfile_and_ingestion_order_serialize_identically() {
        let mut ingest = ingestion(IngestionStatus::Complete);
        let original = &ingest.files[0];
        let second = DependencyFile {
            path: "nested/Cargo.lock".into(),
            kind: original.kind,
            blob: original.blob.clone(),
            size: original.size,
            bytes: original.bytes.clone(),
        };
        ingest.files.push(second);
        let parsed = parsed();
        let first = [
            Lockfile {
                path: "Cargo.lock",
                parsed: &parsed,
                manifests: &[],
            },
            Lockfile {
                path: "nested/Cargo.lock",
                parsed: &parsed,
                manifests: &[],
            },
        ];
        let expected = assemble(&ingest, &first, None).unwrap().to_json().unwrap();
        ingest.files.reverse();
        let reversed = [
            Lockfile {
                path: "nested/Cargo.lock",
                parsed: &parsed,
                manifests: &[],
            },
            Lockfile {
                path: "Cargo.lock",
                parsed: &parsed,
                manifests: &[],
            },
        ];
        assert_eq!(
            expected,
            assemble(&ingest, &reversed, None)
                .unwrap()
                .to_json()
                .unwrap()
        );
    }

    #[test]
    #[ignore = "manual local report benchmark; set NIGHTJAR_REPORT_BENCH_SIZE"]
    fn benchmark_report_assembly_and_serialization() {
        use std::time::Instant;
        let count: usize = std::env::var("NIGHTJAR_REPORT_BENCH_SIZE")
            .unwrap()
            .parse()
            .unwrap();
        assert!(count <= 20_000);
        let mut lock = String::from("version = 4\n");
        for index in 0..count {
            use std::fmt::Write as _;
            writeln!(lock, "[[package]]\nname = 'pkg{index}'\nversion = '1.0.0'\nsource = 'registry+https://github.com/rust-lang/crates.io-index'").unwrap();
        }
        let mut ingest = ingestion(IngestionStatus::Complete);
        ingest.files[0].bytes = Arc::from(lock.as_bytes());
        ingest.files[0].size = lock.len();
        let parsed = parse_lockfile(Ecosystem::Cargo, lock.as_bytes(), &[]);
        let locks = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        for run in 0..6 {
            let start = Instant::now();
            let report = assemble(&ingest, &locks, None).unwrap();
            let assembly = start.elapsed();
            let start = Instant::now();
            let json = report.to_json().unwrap();
            println!(
                "count={count} input_bytes={} run={run} assembly_us={} serialization_us={} output_bytes={}",
                lock.len(),
                assembly.as_micros(),
                start.elapsed().as_micros(),
                json.len()
            );
        }
    }

    #[tokio::test]
    #[ignore = "requires controlled frozen M05 comparator corpus"]
    async fn frozen_comparator_through_report_with_path() {
        let root = std::path::PathBuf::from(std::env::var_os("NIGHTJAR_M05_CORPUS").unwrap());
        let affected = std::fs::read(root.join("affected/package-lock.json")).unwrap();
        let prior = std::fs::read(root.join("prior/package-lock.json")).unwrap();
        let reports = [
            parse_lockfile(Ecosystem::Npm, &affected, &[]),
            parse_lockfile(Ecosystem::Npm, &prior, &[]),
        ];
        let mut ingest = ingestion(IngestionStatus::Complete);
        ingest.files.clear();
        for (path, bytes) in [
            ("affected/package-lock.json", &affected),
            ("prior/package-lock.json", &prior),
        ] {
            ingest.files.push(DependencyFile {
                path: path.into(),
                kind: FileKind::NpmLock,
                blob: ObjectId::try_from(if path.starts_with("affected") {
                    "3".repeat(40)
                } else {
                    "4".repeat(40)
                })
                .unwrap(),
                size: bytes.len(),
                bytes: Arc::from(bytes.as_slice()),
            });
        }
        let public = PublicNpm::from([
            (
                "supplychain-firewall-benchmark-hello".into(),
                "1.10.2".into(),
            ),
            (
                "supplychain-firewall-benchmark-hello".into(),
                "1.10.1".into(),
            ),
        ]);
        let paths = ["affected/package-lock.json", "prior/package-lock.json"];
        let inputs: Vec<_> = paths
            .iter()
            .zip(&reports)
            .map(|(path, report)| AdvisoryInput {
                lockfile: path,
                report,
            })
            .collect();
        let advisory = Matcher::new(frozen_mal()).scan(&inputs, &public).await;
        let locks: Vec<_> = paths
            .iter()
            .zip(&reports)
            .map(|(path, parsed)| Lockfile {
                path,
                parsed,
                manifests: &[],
            })
            .collect();
        let report = assemble(
            &ingest,
            &locks,
            Some(Intelligence {
                snapshot: "frozen-m05",
                result: &advisory,
                public_npm: &public,
            }),
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&report.to_json().unwrap()).unwrap();
        let mut actual = BTreeSet::new();
        let coverages = value["intelligence"]["result"]["packages"]
            .as_array()
            .unwrap();
        assert_eq!(
            coverages
                .iter()
                .filter(|c| c["status"] == "queried")
                .count(),
            2
        );
        assert_eq!(
            coverages
                .iter()
                .filter(|c| c["status"] == "skipped")
                .count(),
            1
        );
        assert_eq!(value["ingestion"]["commit"], "1".repeat(40));
        assert_eq!(value["lockfiles"][0]["blob"], "3".repeat(40));
        for coverage in value["intelligence"]["result"]["packages"]
            .as_array()
            .unwrap()
        {
            for finding in coverage["findings"].as_array().unwrap() {
                assert!(actual.insert((
                    coverage["query"]["name"].as_str().unwrap().to_owned(),
                    coverage["query"]["version"].as_str().unwrap().to_owned(),
                    finding["id"].as_str().unwrap().to_owned(),
                )));
                assert!(finding["aliases"].as_array().unwrap().is_empty());
                assert_eq!(finding["records"].as_array().unwrap().len(), 1);
                assert_eq!(coverage["locations"].as_array().unwrap().len(), 1);
                assert_eq!(coverage["locations"][0]["lockfile"], paths[0]);
                assert_eq!(
                    coverage["locations"][0]["package_id"],
                    "node_modules/supplychain-firewall-benchmark-hello"
                );
                assert_eq!(
                    finding["records"][0]["sha256"],
                    "9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6"
                );
            }
        }
        let comparator: serde_json::Value =
            serde_json::from_slice(&std::fs::read(root.join("comparator.json")).unwrap()).unwrap();
        let expected: BTreeSet<_> = comparator["results"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|r| r["packages"].as_array().unwrap())
            .flat_map(|p| {
                p["vulnerabilities"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(move |v| {
                        (
                            p["package"]["name"].as_str().unwrap().to_owned(),
                            p["package"]["version"].as_str().unwrap().to_owned(),
                            v["id"].as_str().unwrap().to_owned(),
                        )
                    })
            })
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(actual.len(), 1);
        let graph = &value["graph"];
        let path = graph["paths"][0]["nodes"].as_array().unwrap();
        assert_eq!(path.len(), 2);
        for node in path {
            assert_eq!(
                graph["nodes"][node.as_u64().unwrap() as usize]["lockfile"],
                paths[0]
            );
        }
        assert_eq!(
            graph["nodes"][path[1].as_u64().unwrap() as usize]["package"]["version"],
            "1.10.2"
        );
        assert_eq!(
            graph["nodes"][path[0].as_u64().unwrap() as usize]["package"]["id"],
            ""
        );
        assert_eq!(
            graph["nodes"][path[1].as_u64().unwrap() as usize]["package"]["id"],
            "node_modules/supplychain-firewall-benchmark-hello"
        );
        assert_eq!(value["heuristics"], "not_evaluated");
        assert_eq!(value["status"], "partial");
    }

    #[tokio::test]
    #[ignore = "manual full offline pipeline benchmark"]
    async fn benchmark_full_offline_pipeline() {
        use std::time::Instant;
        let count: usize = std::env::var("NIGHTJAR_PIPELINE_SIZE")
            .unwrap()
            .parse()
            .unwrap();
        assert!(count <= 16_000);
        let name = "supplychain-firewall-benchmark-hello";
        let mut entries = serde_json::Map::new();
        entries.insert("".into(), serde_json::json!({"name":"fixture-app","version":"1.0.0","dependencies":{name:"1.10.2"}}));
        entries.insert(format!("node_modules/{name}"), serde_json::json!({"version":"1.10.2","resolved":format!("https://registry.npmjs.org/{name}/-/{name}-1.10.2.tgz")}));
        for index in 0..count {
            let pkg = format!("pkg{index}");
            entries.insert(format!("node_modules/{pkg}"), serde_json::json!({"version":"1.0.0","resolved":format!("https://registry.npmjs.org/{pkg}/-/{pkg}-1.0.0.tgz")}));
        }
        let bytes =
            serde_json::to_vec(&serde_json::json!({"lockfileVersion":3,"packages":entries}))
                .unwrap();
        assert!(bytes.len() <= 2 * 1024 * 1024);
        let mut ingest = ingestion(IngestionStatus::Complete);
        ingest.files[0].path = "package-lock.json".into();
        ingest.files[0].kind = FileKind::NpmLock;
        ingest.files[0].size = bytes.len();
        ingest.files[0].bytes = Arc::from(bytes.as_slice());
        let public = PublicNpm::from([(name.into(), "1.10.2".into())]);
        for run in 0..6 {
            let start = Instant::now();
            let parsed = parse_lockfile(Ecosystem::Npm, &bytes, &[]);
            let parse = start.elapsed();
            let start = Instant::now();
            let advisory = Matcher::new(frozen_mal())
                .scan(
                    &[AdvisoryInput {
                        lockfile: "package-lock.json",
                        report: &parsed,
                    }],
                    &public,
                )
                .await;
            let matching = start.elapsed();
            let start = Instant::now();
            let report = assemble(
                &ingest,
                &[Lockfile {
                    path: "package-lock.json",
                    parsed: &parsed,
                    manifests: &[],
                }],
                Some(Intelligence {
                    snapshot: "frozen-m05",
                    result: &advisory,
                    public_npm: &public,
                }),
            )
            .unwrap();
            let assembly_graph = start.elapsed();
            let start = Instant::now();
            let output = report.to_json().unwrap();
            let serialization = start.elapsed();
            let value: serde_json::Value = serde_json::from_slice(&output).unwrap();
            assert_eq!(value["graph"]["paths"].as_array().unwrap().len(), 1);
            println!(
                "count={count} input_bytes={} run={run} parse_us={} matching_us={} assembly_graph_us={} serialization_us={} output_bytes={}",
                bytes.len(),
                parse.as_micros(),
                matching.as_micros(),
                assembly_graph.as_micros(),
                serialization.as_micros(),
                output.len()
            );
        }
    }

    #[tokio::test]
    async fn frozen_malware_record_traces_matcher_to_report() {
        use crate::advisory::{
            AdvisoryInput, AdvisoryRecord, AdvisoryRef, IntelligenceProvider, Matcher, PageQuery,
            ProviderError, QueryPage,
        };
        struct Frozen(AdvisoryRecord);
        impl IntelligenceProvider for Frozen {
            fn source(&self) -> &'static str {
                "pinned-openssf"
            }
            async fn query_page(
                &self,
                queries: &[PageQuery],
            ) -> Result<Vec<QueryPage>, ProviderError> {
                Ok(queries
                    .iter()
                    .map(|_| QueryPage {
                        advisories: vec![self.0.reference()],
                        next_page_token: None,
                    })
                    .collect())
            }
            async fn advisory(&self, _: &AdvisoryRef) -> Result<AdvisoryRecord, ProviderError> {
                Ok(self.0.clone())
            }
        }
        let name = "supplychain-firewall-benchmark-hello";
        let bytes = format!(
            r#"{{"lockfileVersion":3,"packages":{{"node_modules/{name}":{{"version":"1.10.2","resolved":"https://registry.npmjs.org/{name}/-/{name}-1.10.2.tgz"}}}}}}"#
        );
        let mut ingest = ingestion(IngestionStatus::Complete);
        ingest.files[0].path = "package-lock.json".into();
        ingest.files[0].kind = FileKind::NpmLock;
        ingest.files[0].bytes = Arc::from(bytes.as_bytes());
        let parsed = parse_lockfile(Ecosystem::Npm, bytes.as_bytes(), &[]);
        let public = PublicNpm::from([(name.into(), "1.10.2".into())]);
        let raw = include_bytes!("../tests/fixtures/m05/MAL-2025-48401.json");
        let advisory = Matcher::new(Frozen(AdvisoryRecord::decode(raw).unwrap()))
            .scan(
                &[AdvisoryInput {
                    lockfile: "package-lock.json",
                    report: &parsed,
                }],
                &public,
            )
            .await;
        let report = assemble(
            &ingest,
            &[Lockfile {
                path: "package-lock.json",
                parsed: &parsed,
                manifests: &[],
            }],
            Some(Intelligence {
                snapshot: "fixture",
                result: &advisory,
                public_npm: &public,
            }),
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&report.to_json().unwrap()).unwrap();
        let group = &value["intelligence"]["result"]["packages"][0];
        assert_eq!(group["query"]["name"], name);
        assert_eq!(group["query"]["version"], "1.10.2");
        assert_eq!(
            group["locations"][0]["package_id"],
            format!("node_modules/{name}")
        );
        assert_eq!(group["findings"].as_array().unwrap().len(), 1);
        assert_eq!(group["findings"][0]["id"], "MAL-2025-48401");
        assert_eq!(
            group["findings"][0]["records"][0]["sha256"],
            "9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6"
        );
        assert_eq!(
            value["graph"]["affected"][0]["advisory_ids"][0],
            "MAL-2025-48401"
        );
    }

    #[tokio::test]
    async fn synthetic_alias_records_remain_one_finding_in_report() {
        struct AliasFixture(Vec<AdvisoryRecord>);
        impl IntelligenceProvider for AliasFixture {
            fn source(&self) -> &'static str {
                "synthetic-alias-fixture"
            }
            async fn query_page(
                &self,
                queries: &[PageQuery],
            ) -> Result<Vec<QueryPage>, ProviderError> {
                Ok(queries
                    .iter()
                    .map(|_| QueryPage {
                        advisories: self.0.iter().map(AdvisoryRecord::reference).collect(),
                        next_page_token: None,
                    })
                    .collect())
            }
            async fn advisory(
                &self,
                reference: &AdvisoryRef,
            ) -> Result<AdvisoryRecord, ProviderError> {
                self.0
                    .iter()
                    .find(|r| r.reference() == *reference)
                    .cloned()
                    .ok_or(ProviderError::NotFound)
            }
        }
        let record = |id: &str, alias: &str| {
            AdvisoryRecord::decode(&serde_json::to_vec(&serde_json::json!({"id":id,"modified":"2025-01-01T00:00:00Z","aliases":[alias],"affected":[{"package":{"ecosystem":"crates.io","name":"demo"},"versions":["1.0.0"]}]})).unwrap()).unwrap()
        };
        let ingest = ingestion(IngestionStatus::Complete);
        let parsed = parsed();
        let advisory = Matcher::new(AliasFixture(vec![
            record("TEST-A", "TEST-B"),
            record("TEST-B", "TEST-A"),
        ]))
        .scan(
            &[AdvisoryInput {
                lockfile: "Cargo.lock",
                report: &parsed,
            }],
            &PublicNpm::new(),
        )
        .await;
        let public = PublicNpm::new();
        let report = assemble(
            &ingest,
            &[Lockfile {
                path: "Cargo.lock",
                parsed: &parsed,
                manifests: &[],
            }],
            Some(Intelligence {
                snapshot: "synthetic",
                result: &advisory,
                public_npm: &public,
            }),
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&report.to_json().unwrap()).unwrap();
        let findings = value["intelligence"]["result"]["packages"][0]["findings"]
            .as_array()
            .unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0]["id"], "TEST-A");
        assert_eq!(findings[0]["aliases"][0], "TEST-B");
        assert_eq!(findings[0]["records"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn skipped_queries_and_failed_ingestion_remain_explicit() {
        let ingest = ingestion(IngestionStatus::Failed);
        let parsed = parsed();
        let advisory = advisories(&parsed, CoverageStatus::Failed);
        let public = PublicNpm::new();
        let lock = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        let report = assemble(
            &ingest,
            &lock,
            Some(Intelligence {
                snapshot: "fixture-v1",
                result: &advisory,
                public_npm: &public,
            }),
        )
        .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&report.to_json().unwrap()).unwrap();
        assert_eq!(json["status"], "failed");
        assert_eq!(
            json["intelligence"]["result"]["packages"][0]["status"],
            "failed"
        );
        assert_eq!(
            json["intelligence"]["snapshot_provenance"],
            "caller_supplied"
        );
    }

    #[test]
    fn rejects_missing_or_duplicate_occurrences() {
        let ingest = ingestion(IngestionStatus::Complete);
        let parsed = parsed();
        let lock = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        let mut advisory = advisories(&parsed, CoverageStatus::Queried);
        let duplicate = advisory.packages[0].locations[0].clone();
        advisory.packages[0].locations.push(duplicate);
        assert!(matches!(
            assemble(
                &ingest,
                &lock,
                Some(Intelligence {
                    snapshot: "v1",
                    result: &advisory,
                    public_npm: &PublicNpm::new()
                })
            ),
            Err(ReportError::InconsistentInputs)
        ));
        assert!(matches!(
            assemble(&ingest, &[], None),
            Err(ReportError::InconsistentInputs)
        ));
    }

    #[test]
    fn rejects_wrong_blob_parse_and_wrong_query_version() {
        let mut ingest = ingestion(IngestionStatus::Complete);
        let parsed = parsed();
        let lock = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        ingest.files[0].bytes = Arc::from(&b"version = 4\n"[..]);
        assert!(matches!(
            assemble(&ingest, &lock, None),
            Err(ReportError::InconsistentInputs)
        ));
        let ingest = ingestion(IngestionStatus::Complete);
        let mut advisory = advisories(&parsed, CoverageStatus::Queried);
        advisory.packages[0].query = Some(PackageQuery::new(Ecosystem::Cargo, "demo", "2.0.0"));
        assert!(matches!(
            assemble(
                &ingest,
                &lock,
                Some(Intelligence {
                    snapshot: "v1",
                    result: &advisory,
                    public_npm: &PublicNpm::new(),
                })
            ),
            Err(ReportError::InconsistentInputs)
        ));
    }

    #[test]
    fn input_incomplete_retains_coverage_gap() {
        let ingest = ingestion(IngestionStatus::Complete);
        let parsed = parsed();
        let lock = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        let advisory = AdvisoryReport {
            provider: "fixture",
            input_incomplete: true,
            packages: vec![],
        };
        let public = PublicNpm::new();
        let report = assemble(
            &ingest,
            &lock,
            Some(Intelligence {
                snapshot: "v1",
                result: &advisory,
                public_npm: &public,
            }),
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&report.to_json().unwrap()).unwrap();
        assert_eq!(value["status"], "partial");
        assert_eq!(value["intelligence"]["result"]["input_incomplete"], true);
    }

    #[test]
    fn rejects_public_match_for_local_package_with_same_coordinate() {
        let mut ingest = ingestion(IngestionStatus::Complete);
        let bytes = b"version = 4\n[[package]]\nname = 'demo'\nversion = '1.0.0'\n";
        ingest.files[0].bytes = Arc::from(&bytes[..]);
        let parsed = parse_lockfile(Ecosystem::Cargo, bytes, &[]);
        let lock = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        let advisory = advisories(&parsed, CoverageStatus::Queried);
        assert!(matches!(
            assemble(
                &ingest,
                &lock,
                Some(Intelligence {
                    snapshot: "v1",
                    result: &advisory,
                    public_npm: &PublicNpm::new()
                })
            ),
            Err(ReportError::InconsistentInputs)
        ));
    }

    #[test]
    fn unsupported_and_malformed_only_have_distinct_states() {
        for (bytes, expected) in [
            (&b"version = 99\n"[..], "unsupported"),
            (&b"not = [valid"[..], "failed"),
        ] {
            let mut ingest = ingestion(IngestionStatus::Complete);
            ingest.files[0].bytes = Arc::from(bytes);
            let parsed = parse_lockfile(Ecosystem::Cargo, bytes, &[]);
            let lock = [Lockfile {
                path: "Cargo.lock",
                parsed: &parsed,
                manifests: &[],
            }];
            let report = assemble(&ingest, &lock, None).unwrap();
            let value: serde_json::Value =
                serde_json::from_slice(&report.to_json().unwrap()).unwrap();
            assert_eq!(value["status"], expected);
        }
        let mut ingest = ingestion(IngestionStatus::Partial);
        ingest.files[0].bytes = Arc::from(&b"version = 99\n"[..]);
        let parsed = parse_lockfile(Ecosystem::Cargo, ingest.files[0].bytes(), &[]);
        let report = assemble(
            &ingest,
            &[Lockfile {
                path: "Cargo.lock",
                parsed: &parsed,
                manifests: &[],
            }],
            None,
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&report.to_json().unwrap()).unwrap();
        assert_eq!(value["status"], "failed");
    }

    #[test]
    fn report_retains_finding_evidence_and_graph_occurrence() {
        use crate::advisory::{AffectedBy, Finding, FindingCategory, RecordEvidence};
        let ingest = ingestion(IngestionStatus::Complete);
        let parsed = parsed();
        let lock = [Lockfile {
            path: "Cargo.lock",
            parsed: &parsed,
            manifests: &[],
        }];
        let mut advisory = advisories(&parsed, CoverageStatus::Queried);
        advisory.packages[0].findings.push(Finding {
            category: FindingCategory::PublishedMalware,
            id: "MAL-TEST".into(),
            aliases: vec![],
            fixed_versions: vec![],
            records: vec![RecordEvidence {
                id: "MAL-TEST".into(),
                modified: "2025-01-01T00:00:00Z".into(),
                published: None,
                aliases: vec![],
                sha256: "a".repeat(64),
                affected_by: vec![AffectedBy::ListedVersion {
                    version: "1.0.0".into(),
                }],
            }],
        });
        let public = PublicNpm::new();
        let report = assemble(
            &ingest,
            &lock,
            Some(Intelligence {
                snapshot: "fixture",
                result: &advisory,
                public_npm: &public,
            }),
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&report.to_json().unwrap()).unwrap();
        assert_eq!(
            value["intelligence"]["result"]["packages"][0]["findings"][0]["records"][0]["sha256"],
            "a".repeat(64)
        );
        assert_eq!(value["graph"]["affected"][0]["advisory_ids"][0], "MAL-TEST");
        assert_eq!(value["status"], "partial"); // no manifest root evidence
    }

    #[test]
    fn serialized_finding_has_exact_dependency_path() {
        use crate::advisory::{Finding, FindingCategory, SkipReason};
        let bytes = br#"{"name":"app","version":"1.0.0","lockfileVersion":3,"packages":{"":{"name":"app","version":"1.0.0","dependencies":{"demo":"1.0.0"}},"node_modules/demo":{"version":"1.0.0","resolved":"https://registry.npmjs.org/demo/-/demo-1.0.0.tgz"}}}"#;
        let mut ingest = ingestion(IngestionStatus::Complete);
        ingest.files[0].path = "package-lock.json".into();
        ingest.files[0].kind = FileKind::NpmLock;
        ingest.files[0].bytes = Arc::from(&bytes[..]);
        let parsed = parse_lockfile(Ecosystem::Npm, bytes, &[]);
        let dep = parsed
            .packages
            .iter()
            .find(|p| p.id == "node_modules/demo")
            .unwrap();
        let advisory = AdvisoryReport {
            provider: "fixture",
            input_incomplete: false,
            packages: vec![
                PackageCoverage {
                    status: CoverageStatus::Skipped,
                    query: None,
                    package: None,
                    locations: vec![Occurrence {
                        lockfile: "package-lock.json".into(),
                        package_id: "".into(),
                    }],
                    skip_reason: Some(SkipReason::IneligibleOrigin),
                    problems: BTreeSet::new(),
                    withdrawn: vec![],
                    findings: vec![],
                },
                PackageCoverage {
                    status: CoverageStatus::Queried,
                    query: Some(PackageQuery::new(Ecosystem::Npm, "demo", "1.0.0")),
                    package: None,
                    locations: vec![Occurrence {
                        lockfile: "package-lock.json".into(),
                        package_id: dep.id.clone(),
                    }],
                    skip_reason: None,
                    problems: BTreeSet::new(),
                    withdrawn: vec![],
                    findings: vec![Finding {
                        category: FindingCategory::Vulnerability,
                        id: "TEST-1".into(),
                        aliases: vec![],
                        records: vec![crate::advisory::RecordEvidence {
                            id: "TEST-1".into(),
                            modified: "2025-01-01T00:00:00Z".into(),
                            published: None,
                            aliases: vec![],
                            sha256: "a".repeat(64),
                            affected_by: vec![crate::advisory::AffectedBy::ListedVersion {
                                version: "1.0.0".into(),
                            }],
                        }],
                        fixed_versions: vec![],
                    }],
                },
            ],
        };
        let public = PublicNpm::from([("demo".into(), "1.0.0".into())]);
        let report = assemble(
            &ingest,
            &[Lockfile {
                path: "package-lock.json",
                parsed: &parsed,
                manifests: &[],
            }],
            Some(Intelligence {
                snapshot: "fixture",
                result: &advisory,
                public_npm: &public,
            }),
        )
        .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&report.to_json().unwrap()).unwrap();
        let graph = &value["graph"];
        let path = graph["paths"][0]["nodes"].as_array().unwrap();
        assert_eq!(path.len(), 2);
        assert_eq!(
            graph["nodes"][path[0].as_u64().unwrap() as usize]["package"]["id"],
            ""
        );
        assert_eq!(
            graph["nodes"][path[1].as_u64().unwrap() as usize]["package"]["id"],
            "node_modules/demo"
        );
        let mut reordered = advisory.clone();
        reordered.packages.reverse();
        let other = assemble(
            &ingest,
            &[Lockfile {
                path: "package-lock.json",
                parsed: &parsed,
                manifests: &[],
            }],
            Some(Intelligence {
                snapshot: "fixture",
                result: &reordered,
                public_npm: &public,
            }),
        )
        .unwrap();
        assert_eq!(report.to_json().unwrap(), other.to_json().unwrap());
    }
}
