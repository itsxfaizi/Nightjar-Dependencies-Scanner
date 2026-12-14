//! Bounded scan pipeline: ingestion, parsing, advisory matching and report assembly.

use axum::response::IntoResponse;
use nightjar_scanner::advisory::{AdvisoryInput, IntelligenceProvider, Matcher, PublicNpm};
use nightjar_scanner::report::{self, Intelligence, Lockfile};
use nightjar_scanner::{
    Ecosystem, FileKind, Ingestion, ManifestInput, ParseReport, RepoRequest, parse_lockfile,
};

const MAX_MANIFESTS_PER_LOCKFILE: usize = 8;
const SNAPSHOT: &str = "live-unversioned";

/// A parsed lockfile with the retained manifest paths used to produce it.
struct ParsedLock<'a> {
    path: &'a str,
    report: ParseReport,
    manifests: Vec<&'a str>,
}

/// Parse every supported lockfile in an immutable ingestion.
fn parse_lockfiles<'a>(ingestion: &'a Ingestion) -> Result<Vec<ParsedLock<'a>>, ScanFailure> {
    let mut parsed = Vec::new();
    for file in &ingestion.files {
        let (ecosystem, kind) = match file.kind {
            FileKind::CargoLock => (Ecosystem::Cargo, FileKind::CargoLock),
            FileKind::NpmLock => (Ecosystem::Npm, FileKind::NpmLock),
            _ => continue,
        };
        let parent = file.path.rsplit_once('/').map_or("", |(dir, _)| dir);
        let manifests: Vec<&str> = ingestion
            .files
            .iter()
            .filter(|candidate| {
                candidate.kind != kind
                    && candidate.path.rsplit_once('/').map_or("", |(dir, _)| dir) == parent
                    && matches!(
                        (ecosystem, candidate.kind),
                        (Ecosystem::Cargo, FileKind::CargoManifest)
                            | (Ecosystem::Npm, FileKind::NpmManifest)
                    )
            })
            .map(|candidate| candidate.path.as_str())
            .collect();
        if manifests.len() > MAX_MANIFESTS_PER_LOCKFILE {
            return Err(ScanFailure::limit("more than eight colocated manifests"));
        }
        let manifest_inputs: Vec<ManifestInput<'_>> = manifests
            .iter()
            .map(|path| {
                let manifest = ingestion
                    .files
                    .iter()
                    .find(|candidate| candidate.path == *path)
                    .expect("manifest path came from ingestion");
                ManifestInput {
                    path,
                    bytes: manifest.bytes(),
                }
            })
            .collect();
        let report = parse_lockfile(ecosystem, file.bytes(), &manifest_inputs);
        parsed.push(ParsedLock {
            path: file.path.as_str(),
            report,
            manifests,
        });
    }
    Ok(parsed)
}

/// Corroborate public npm coordinates from registry-scoped lockfile sources.
fn public_npm(parsed: &[ParsedLock<'_>]) -> PublicNpm {
    let mut public = PublicNpm::new();
    for lock in parsed {
        if lock.report.ecosystem != Ecosystem::Npm {
            continue;
        }
        for package in &lock.report.packages {
            if package.source.kind == nightjar_scanner::SourceKind::NpmRegistry
                && let (Some(name), Some(version)) = (&package.name, &package.version)
            {
                public.insert((name.clone(), version.clone()));
            }
        }
    }
    public
}

/// Build a bounded JSON report from an immutable ingestion and a provider.
pub async fn build_report<P: IntelligenceProvider>(
    ingestion: &Ingestion,
    provider: P,
) -> Result<Vec<u8>, ScanFailure> {
    let parsed = parse_lockfiles(ingestion)?;
    let public = public_npm(&parsed);
    let inputs: Vec<AdvisoryInput<'_>> = parsed
        .iter()
        .map(|lock| AdvisoryInput {
            lockfile: lock.path,
            report: &lock.report,
        })
        .collect();
    let advisory = Matcher::new(provider).scan(&inputs, &public).await;
    let locks: Vec<Lockfile<'_>> = parsed
        .iter()
        .map(|lock| Lockfile {
            path: lock.path,
            parsed: &lock.report,
            manifests: &lock.manifests,
        })
        .collect();
    let report = report::assemble(
        ingestion,
        &locks,
        Some(Intelligence {
            snapshot: SNAPSHOT,
            result: &advisory,
            public_npm: &public,
        }),
    )
    .map_err(ScanFailure::report)?;
    report.to_json().map_err(ScanFailure::report)
}

/// Failure returned by a scan, with a stable client-visible code.
#[derive(Debug)]
pub struct ScanFailure {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
    pub retry_after: Option<u64>,
}

impl ScanFailure {
    pub fn upstream(error: nightjar_scanner::Error) -> Self {
        let (status, code, message, retry_after) = crate::error_parts(&error);
        Self {
            status: status.as_u16(),
            code,
            message: message.into(),
            retry_after,
        }
    }

    fn report(error: report::ReportError) -> Self {
        let (status, code, message) = match error {
            report::ReportError::Limit => (
                422,
                "report_limit",
                "The scan exceeded a report input or output limit.",
            ),
            report::ReportError::InconsistentInputs
            | report::ReportError::InvalidSnapshot
            | report::ReportError::Serialization => {
                (500, "report_invalid", "The report could not be assembled.")
            }
        };
        Self {
            status,
            code,
            message: message.into(),
            retry_after: None,
        }
    }

    fn limit(reason: &str) -> Self {
        Self {
            status: 422,
            code: "scan_limit",
            message: format!("The scan exceeded its limit: {reason}."),
            retry_after: None,
        }
    }

    pub fn busy() -> Self {
        Self {
            status: 503,
            code: "scan_busy",
            message: "The service is busy; retry shortly.".into(),
            retry_after: Some(1),
        }
    }

    pub fn timeout() -> Self {
        Self {
            status: 504,
            code: "scan_timeout",
            message: "The scan exceeded its time limit.".into(),
            retry_after: None,
        }
    }

    pub fn rate_limited(retry_after: u64) -> Self {
        Self {
            status: 429,
            code: "scan_rate_limited",
            message: "The hourly scan allowance is exhausted; retry later.".into(),
            retry_after: Some(retry_after.min(300)),
        }
    }

    pub fn response(&self) -> axum::response::Response {
        let mut headers = Vec::new();
        if let Some(seconds) = self.retry_after {
            headers.push(("retry-after", seconds.to_string()));
        }
        let mut response = axum::Json(serde_json::json!({
            "error": self.code,
            "message": self.message,
        }))
        .into_response();
        *response.status_mut() = axum::http::StatusCode::from_u16(self.status)
            .unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
        for (name, value) in headers {
            if let Ok(value) = axum::http::HeaderValue::from_str(value.as_str()) {
                response.headers_mut().insert(name, value);
            }
        }
        response
    }
}

/// Validate and normalize a scan endpoint request.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScanInput {
    pub repository: String,
    #[serde(default)]
    pub commit: Option<String>,
}

pub fn parse_request(input: &ScanInput) -> Result<RepoRequest, nightjar_scanner::Error> {
    RepoRequest::parse(&input.repository, input.commit.as_deref())
}

#[cfg(test)]
mod tests {
    use super::{build_report, parse_lockfiles};
    use nightjar_scanner::advisory::{
        AdvisoryRecord, AdvisoryRef, IntelligenceProvider, PageQuery, ProviderError, QueryPage,
    };
    use nightjar_scanner::{DependencyFile, FileKind, Ingestion, IngestionStatus, ObjectId};

    struct Frozen(AdvisoryRecord);

    impl IntelligenceProvider for Frozen {
        fn source(&self) -> &'static str {
            "pinned-openssf"
        }

        async fn query_page(&self, queries: &[PageQuery]) -> Result<Vec<QueryPage>, ProviderError> {
            Ok(queries
                .iter()
                .map(|query| QueryPage {
                    advisories: if query.package.name() == "supplychain-firewall-benchmark-hello" {
                        vec![self.0.reference()]
                    } else {
                        Vec::new()
                    },
                    next_page_token: None,
                })
                .collect())
        }

        async fn advisory(&self, reference: &AdvisoryRef) -> Result<AdvisoryRecord, ProviderError> {
            if self.0.reference() == *reference {
                Ok(self.0.clone())
            } else {
                Err(ProviderError::NotFound)
            }
        }
    }

    fn fixture_ingestion() -> Ingestion {
        let name = "supplychain-firewall-benchmark-hello";
        let mut packages = serde_json::Map::new();
        packages.insert(
            String::new(),
            serde_json::json!({
                "name": "app",
                "version": "1.0.0",
                "dependencies": {name: "1.10.2"}
            }),
        );
        packages.insert(
            format!("node_modules/{name}"),
            serde_json::json!({
                "version": "1.10.2",
                "resolved": format!("https://registry.npmjs.org/{name}/-/{name}-1.10.2.tgz")
            }),
        );
        let manifest = serde_json::json!({
            "name": "app",
            "version": "1.0.0",
            "lockfileVersion": 3,
            "packages": packages
        });
        let bytes = serde_json::to_vec(&manifest).unwrap();
        Ingestion {
            repository: "https://github.com/example/project".into(),
            commit: ObjectId::try_from("1".repeat(40)).unwrap(),
            tree: ObjectId::try_from("2".repeat(40)).unwrap(),
            status: IngestionStatus::Complete,
            files: vec![DependencyFile::new(
                "package-lock.json",
                FileKind::NpmLock,
                ObjectId::try_from("3".repeat(40)).unwrap(),
                bytes.len(),
                std::sync::Arc::from(bytes),
            )],
            issues: Vec::new(),
            omitted_issues: 0,
        }
    }

    #[tokio::test]
    async fn build_report_links_frozen_malware_to_occurrence_and_path() {
        let record = AdvisoryRecord::decode(include_bytes!(
            "../../nightjar-scanner/tests/fixtures/m05/MAL-2025-48401.json"
        ))
        .unwrap();
        let json = build_report(&fixture_ingestion(), Frozen(record))
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert_eq!(value["heuristics"], "not_evaluated");
        assert_eq!(value["severity"], "unknown");
        assert_eq!(value["confidence"], "unknown");
        assert_eq!(value["runtime_reachability"], "unknown");

        let packages = value["intelligence"]["result"]["packages"]
            .as_array()
            .expect("advisory packages");
        let finding = packages
            .iter()
            .flat_map(|package| package["findings"].as_array().unwrap())
            .find(|finding| finding["id"] == "MAL-2025-48401")
            .expect("malware finding");
        assert_eq!(finding["category"], "published_malware");
        assert_eq!(
            finding["records"][0]["sha256"],
            "9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6"
        );

        let graph = &value["graph"];
        assert_eq!(graph["paths"].as_array().unwrap().len(), 1);
        assert_eq!(graph["paths"][0]["nodes"].as_array().unwrap().len(), 2);
        assert_eq!(graph["affected"][0]["advisory_ids"][0], "MAL-2025-48401");
        let node_index = graph["paths"][0]["nodes"][1].as_u64().unwrap() as usize;
        assert_eq!(
            graph["nodes"][node_index]["package"]["id"],
            "node_modules/supplychain-firewall-benchmark-hello"
        );
    }

    #[tokio::test]
    async fn build_report_keeps_incomplete_coverage_explicit() {
        let record = AdvisoryRecord::decode(include_bytes!(
            "../../nightjar-scanner/tests/fixtures/m05/MAL-2025-48401.json"
        ))
        .unwrap();
        let mut ingestion = fixture_ingestion();
        ingestion.status = IngestionStatus::Partial;
        let json = build_report(&ingestion, Frozen(record)).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&json).unwrap();
        assert_eq!(value["status"], "partial");
        assert_eq!(value["ingestion"]["status"], "partial");
    }

    #[tokio::test]
    async fn build_report_reports_skipped_package_identity_without_query() {
        let record = AdvisoryRecord::decode(include_bytes!(
            "../../nightjar-scanner/tests/fixtures/m05/MAL-2025-48401.json"
        ))
        .unwrap();
        let mut ingestion = fixture_ingestion();
        let mut manifest: serde_json::Value =
            serde_json::from_slice(ingestion.files[0].bytes()).unwrap();
        manifest["packages"]["node_modules/private-pkg"] = serde_json::json!({
            "version": "1.0.0",
            "resolved": "https://example.invalid/private-pkg/-/private-pkg-1.0.0.tgz"
        });
        let bytes = serde_json::to_vec(&manifest).unwrap();
        ingestion.files[0] = DependencyFile::new(
            "package-lock.json",
            FileKind::NpmLock,
            ObjectId::try_from("7".repeat(40)).unwrap(),
            bytes.len(),
            std::sync::Arc::from(bytes),
        );

        let json = build_report(&ingestion, Frozen(record)).await.unwrap();
        let value: serde_json::Value = serde_json::from_slice(&json).unwrap();
        let skipped = value["intelligence"]["result"]["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|package| {
                package["status"] == "skipped" && package["package"]["name"] == "private-pkg"
            })
            .expect("skipped private package coverage");
        assert!(skipped["query"].is_null());
        assert_eq!(skipped["package"]["name"], "private-pkg");
        assert_eq!(skipped["package"]["version"], "1.0.0");
        assert_eq!(skipped["skip_reason"], "ineligible_origin");
    }

    #[test]
    fn parse_lockfiles_selects_only_colocated_manifest_of_same_ecosystem() {
        let mut ingestion = fixture_ingestion();
        ingestion.files.push(DependencyFile::new(
            "package.json",
            FileKind::NpmManifest,
            ObjectId::try_from("4".repeat(40)).unwrap(),
            br#"{"name":"root","version":"1.0.0"}"#.len(),
            std::sync::Arc::from(&br#"{"name":"root","version":"1.0.0"}"#[..]),
        ));
        ingestion.files.push(DependencyFile::new(
            "sub/package.json",
            FileKind::NpmManifest,
            ObjectId::try_from("5".repeat(40)).unwrap(),
            br#"{"name":"decoy","version":"2.0.0"}"#.len(),
            std::sync::Arc::from(&br#"{"name":"decoy","version":"2.0.0"}"#[..]),
        ));
        ingestion.files.push(DependencyFile::new(
            "Cargo.toml",
            FileKind::CargoManifest,
            ObjectId::try_from("6".repeat(40)).unwrap(),
            br#"[package]
name = "root"
version = "1.0.0"
"#
            .len(),
            std::sync::Arc::from(&b"[package]\nname = \"root\"\nversion = \"1.0.0\"\n"[..]),
        ));

        let parsed = parse_lockfiles(&ingestion).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].manifests, vec!["package.json"]);
    }
}

#[cfg(test)]
mod m08_validation {
    use super::build_report;
    use nightjar_scanner::advisory::{
        AdvisoryRecord, AdvisoryRef, IntelligenceProvider, PageQuery, ProviderError, QueryPage,
    };
    use nightjar_scanner::{DependencyFile, FileKind, Ingestion, IngestionStatus, ObjectId};
    use serde_json::{Map, Value};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    const MAL: &[u8] = include_bytes!("../../nightjar-scanner/tests/fixtures/m08/mal-0001.json");
    const VULN: &[u8] = include_bytes!("../../nightjar-scanner/tests/fixtures/m08/vuln-0001.json");
    const WITHDRAWN: &[u8] =
        include_bytes!("../../nightjar-scanner/tests/fixtures/m08/withdrawn-0001.json");
    const UNSUPPORTED: &[u8] =
        include_bytes!("../../nightjar-scanner/tests/fixtures/m08/unsupported-0001.json");
    const MAL_SHA: &str = "5e01089ec07231963d18addde3ab01eb11a8fb0e775ea14135d0deaf4be3d424";

    #[derive(Clone, Default)]
    struct MapProvider {
        by_name: HashMap<String, Vec<AdvisoryRecord>>,
        by_id: HashMap<String, AdvisoryRecord>,
        calls: Arc<Mutex<Vec<(String, String)>>>,
    }

    impl MapProvider {
        fn new(records: &[(&str, &[u8])]) -> Self {
            let mut by_name: HashMap<String, Vec<AdvisoryRecord>> = HashMap::new();
            let mut by_id = HashMap::new();
            for (name, raw) in records {
                let record = AdvisoryRecord::decode(raw).expect("m08 fixture");
                by_name
                    .entry((*name).to_string())
                    .or_default()
                    .push(record.clone());
                by_id.insert(record.reference().id.clone(), record);
            }
            Self {
                by_name,
                by_id,
                calls: Arc::default(),
            }
        }
    }

    impl IntelligenceProvider for MapProvider {
        fn source(&self) -> &'static str {
            "m08-held-out"
        }

        async fn query_page(&self, queries: &[PageQuery]) -> Result<Vec<QueryPage>, ProviderError> {
            Ok(queries
                .iter()
                .map(|query| {
                    let name = query.package.name().to_string();
                    let version = query.package.version().to_string();
                    self.calls
                        .lock()
                        .unwrap()
                        .push((name.clone(), version.clone()));
                    let records = self.by_name.get(&name).cloned().unwrap_or_default();
                    QueryPage {
                        advisories: records.iter().map(|record| record.reference()).collect(),
                        next_page_token: None,
                    }
                })
                .collect())
        }

        async fn advisory(&self, reference: &AdvisoryRef) -> Result<AdvisoryRecord, ProviderError> {
            self.by_id
                .get(&reference.id)
                .cloned()
                .ok_or(ProviderError::NotFound)
        }
    }

    fn npm_lock(
        root_deps: &[(&str, &str)],
        entries: &[(&str, &str, &str, Option<&str>)],
    ) -> Vec<u8> {
        let mut dependencies = Map::new();
        for (name, version) in root_deps {
            dependencies.insert((*name).to_string(), Value::String((*version).to_string()));
        }
        let mut packages = Map::new();
        let mut root = Map::new();
        root.insert("name".into(), Value::String("app".to_string()));
        root.insert("version".into(), Value::String("1.0.0".to_string()));
        root.insert("dependencies".into(), Value::Object(dependencies));
        packages.insert(String::new(), Value::Object(root));
        for (path, name, version, resolved) in entries {
            let mut item = serde_json::Map::new();
            item.insert("name".into(), Value::String((*name).to_string()));
            item.insert("version".into(), Value::String((*version).to_string()));
            if let Some(resolved) = resolved {
                item.insert("resolved".into(), Value::String((*resolved).to_string()));
            }
            packages.insert((*path).to_string(), Value::Object(item));
        }
        serde_json::to_vec(&serde_json::json!({"lockfileVersion": 3, "packages": packages}))
            .unwrap()
    }

    fn ingestion(files: Vec<(&str, FileKind, Vec<u8>, usize)>) -> Ingestion {
        Ingestion {
            repository: "https://github.com/example/m08".into(),
            commit: ObjectId::try_from("44".repeat(20)).unwrap(),
            tree: ObjectId::try_from("55".repeat(20)).unwrap(),
            status: IngestionStatus::Complete,
            files: files
                .into_iter()
                .map(|(path, kind, bytes, index)| {
                    DependencyFile::new(
                        path,
                        kind,
                        ObjectId::try_from(format!("{index:040}")).unwrap(),
                        bytes.len(),
                        std::sync::Arc::from(bytes),
                    )
                })
                .collect(),
            issues: Vec::new(),
            omitted_issues: 0,
        }
    }

    async fn build_with<P: IntelligenceProvider>(ingestion: &Ingestion, provider: P) -> Value {
        let json = build_report(ingestion, provider).await.expect("m08 report");
        serde_json::from_slice(&json).expect("m08 json")
    }

    fn build(
        ingestion: &Ingestion,
        provider: MapProvider,
    ) -> impl std::future::Future<Output = Value> {
        build_with(ingestion, provider)
    }

    fn public_url(name: &str, version: &str) -> String {
        format!("https://registry.npmjs.org/{name}/-/{name}-{version}.tgz")
    }

    fn coverage<'a>(value: &'a Value, name: &str) -> &'a Value {
        value["intelligence"]["result"]["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|package| {
                package["query"]["name"].as_str() == Some(name)
                    || package["package"]["name"].as_str() == Some(name)
            })
            .unwrap_or_else(|| panic!("missing coverage for {name}"))
    }

    #[tokio::test]
    async fn heldout_malware_groups_occurrences_without_fix_or_severity() {
        let lock_a = serde_json::to_vec(&serde_json::json!({
            "name": "app",
            "version": "1.0.0",
            "lockfileVersion": 3,
            "packages": {
                "": {
                    "name": "app",
                    "version": "1.0.0",
                    "dependencies": {"alias": "npm:demo-pkg@1.2.3"}
                },
                "node_modules/alias": {
                    "name": "demo-pkg",
                    "version": "1.2.3",
                    "resolved": public_url("demo-pkg", "1.2.3")
                }
            }
        }))
        .unwrap();
        let lock_b = serde_json::to_vec(&serde_json::json!({
            "name": "app",
            "version": "1.0.0",
            "lockfileVersion": 3,
            "packages": {
                "": {
                    "name": "app",
                    "version": "1.0.0",
                    "dependencies": {"outer": "1.0.0"}
                },
                "node_modules/outer": {
                    "name": "outer",
                    "version": "1.0.0",
                    "resolved": public_url("outer", "1.0.0"),
                    "dependencies": {"demo-pkg": "1.2.3"}
                },
                "node_modules/outer/node_modules/demo-pkg": {
                    "name": "demo-pkg",
                    "version": "1.2.3",
                    "resolved": public_url("demo-pkg", "1.2.3")
                }
            }
        }))
        .unwrap();
        let ingestion = ingestion(vec![
            ("a/package-lock.json", FileKind::NpmLock, lock_a, 0),
            ("b/package-lock.json", FileKind::NpmLock, lock_b, 1),
        ]);
        let value = build(&ingestion, MapProvider::new(&[("demo-pkg", MAL)])).await;
        let package = coverage(&value, "demo-pkg");
        assert_eq!(package["status"], "queried");
        let locations = package["locations"].as_array().unwrap();
        assert_eq!(locations.len(), 2);
        let mut paths: Vec<&str> = locations
            .iter()
            .map(|location| location["lockfile"].as_str().unwrap())
            .collect();
        paths.sort();
        assert_eq!(paths, ["a/package-lock.json", "b/package-lock.json"]);
        let ids: Vec<&str> = locations
            .iter()
            .map(|location| location["package_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids.len(), 2);
        assert_ne!(ids[0], ids[1]);
        let findings = package["findings"].as_array().unwrap();
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0]["id"], "MAL-2026-0001");
        assert_eq!(findings[0]["category"], "published_malware");
        assert!(findings[0]["fixed_versions"].as_array().unwrap().is_empty());
        assert_eq!(findings[0]["records"].as_array().unwrap().len(), 1);
        assert_eq!(findings[0]["records"][0]["sha256"], MAL_SHA);
        assert_eq!(value["severity"], "unknown");
        assert_eq!(value["confidence"], "unknown");
        assert_eq!(value["runtime_reachability"], "unknown");
    }

    #[tokio::test]
    async fn heldout_unaffected_coordinate_is_queried_without_finding() {
        let lock = npm_lock(
            &[("demo-pkg", "1.2.4")],
            &[(
                "node_modules/demo-pkg",
                "demo-pkg",
                "1.2.4",
                Some(&public_url("demo-pkg", "1.2.4")),
            )],
        );
        let ingestion = ingestion(vec![("package-lock.json", FileKind::NpmLock, lock, 0)]);
        let provider = MapProvider::new(&[("demo-pkg", MAL)]);
        let probe = provider.clone();
        let value = build(&ingestion, provider).await;
        let package = coverage(&value, "demo-pkg");
        assert_eq!(package["status"], "queried");
        assert!(package["findings"].as_array().unwrap().is_empty());
        assert_eq!(
            probe.calls.lock().unwrap().as_slice(),
            &[("demo-pkg".to_string(), "1.2.4".to_string())]
        );
    }

    #[tokio::test]
    async fn adversarial_origins_skip_without_provider_egress() {
        let lock = npm_lock(
            &[
                ("public-pkg", "1.0.0"),
                ("private-pkg", "1.0.0"),
                ("unknown-pkg", "1.0.0"),
                ("alt-pkg", "1.0.0"),
            ],
            &[
                (
                    "node_modules/public-pkg",
                    "public-pkg",
                    "1.0.0",
                    Some(&public_url("public-pkg", "1.0.0")),
                ),
                (
                    "node_modules/private-pkg",
                    "private-pkg",
                    "1.0.0",
                    Some("https://example.invalid/private-pkg/-/private-pkg-1.0.0.tgz"),
                ),
                ("node_modules/unknown-pkg", "unknown-pkg", "1.0.0", None),
                (
                    "node_modules/alt-pkg",
                    "alt-pkg",
                    "1.0.0",
                    Some("https://registry.example.org/alt-pkg/-/alt-pkg-1.0.0.tgz"),
                ),
            ],
        );
        let ingestion = ingestion(vec![("package-lock.json", FileKind::NpmLock, lock, 0)]);
        let provider = MapProvider::new(&[]);
        let probe = provider.clone();
        let value = build(&ingestion, provider).await;
        let public = coverage(&value, "public-pkg");
        assert_eq!(public["status"], "queried");
        assert!(public["findings"].as_array().unwrap().is_empty());
        for (name, reason) in [
            ("private-pkg", "ineligible_origin"),
            ("unknown-pkg", "unverified_origin"),
            ("alt-pkg", "ineligible_origin"),
        ] {
            let package = coverage(&value, name);
            assert_eq!(package["status"], "skipped", "{name}");
            assert_eq!(package["skip_reason"], reason, "{name}");
            assert!(package["query"].is_null(), "{name} query must stay null");
            assert_eq!(package["package"]["name"], name, "{name} identity");
        }
        assert_eq!(
            probe.calls.lock().unwrap().as_slice(),
            &[("public-pkg".to_string(), "1.0.0".to_string())]
        );
    }

    #[tokio::test]
    async fn heldout_fixed_boundary_and_withdrawn_are_not_active() {
        let below = npm_lock(
            &[("fixed-pkg", "1.9.9")],
            &[(
                "node_modules/fixed-pkg",
                "fixed-pkg",
                "1.9.9",
                Some(&public_url("fixed-pkg", "1.9.9")),
            )],
        );
        let at = npm_lock(
            &[("fixed-pkg", "2.0.0")],
            &[(
                "node_modules/fixed-pkg",
                "fixed-pkg",
                "2.0.0",
                Some(&public_url("fixed-pkg", "2.0.0")),
            )],
        );
        let below_ingestion = ingestion(vec![("package-lock.json", FileKind::NpmLock, below, 0)]);
        let at_ingestion = ingestion(vec![("package-lock.json", FileKind::NpmLock, at, 1)]);
        let below_value = build(&below_ingestion, MapProvider::new(&[("fixed-pkg", VULN)])).await;
        let at_value = build(&at_ingestion, MapProvider::new(&[("fixed-pkg", VULN)])).await;
        let below = coverage(&below_value, "fixed-pkg");
        assert_eq!(below["status"], "queried");
        assert_eq!(below["findings"][0]["id"], "GHSA-m08-0001");
        assert_eq!(
            below["findings"][0]["fixed_versions"],
            serde_json::json!(["2.0.0"])
        );
        let at = coverage(&at_value, "fixed-pkg");
        assert_eq!(at["status"], "queried");
        assert!(at["findings"].as_array().unwrap().is_empty());

        let withdrawn_lock = npm_lock(
            &[("withdrawn-pkg", "1.0.0")],
            &[(
                "node_modules/withdrawn-pkg",
                "withdrawn-pkg",
                "1.0.0",
                Some(&public_url("withdrawn-pkg", "1.0.0")),
            )],
        );
        let withdrawn_ingestion = ingestion(vec![(
            "package-lock.json",
            FileKind::NpmLock,
            withdrawn_lock,
            2,
        )]);
        let withdrawn_value = build(
            &withdrawn_ingestion,
            MapProvider::new(&[("withdrawn-pkg", WITHDRAWN)]),
        )
        .await;
        let withdrawn = coverage(&withdrawn_value, "withdrawn-pkg");
        assert_eq!(withdrawn["status"], "queried");
        assert!(withdrawn["findings"].as_array().unwrap().is_empty());
        assert_eq!(withdrawn["withdrawn"][0]["id"], "GHSA-m08-0002");
    }

    #[tokio::test]
    async fn heldout_unsupported_git_range_is_incomplete_not_clean() {
        let lock = npm_lock(
            &[("git-pkg", "1.0.0")],
            &[(
                "node_modules/git-pkg",
                "git-pkg",
                "1.0.0",
                Some(&public_url("git-pkg", "1.0.0")),
            )],
        );
        let ingestion = ingestion(vec![("package-lock.json", FileKind::NpmLock, lock, 3)]);
        let value = build(&ingestion, MapProvider::new(&[("git-pkg", UNSUPPORTED)])).await;
        let package = coverage(&value, "git-pkg");
        assert_eq!(package["status"], "incomplete");
        assert_ne!(value["status"], "complete");
    }

    #[tokio::test]
    async fn malformed_or_truncated_lockfile_is_not_clean() {
        for (name, bytes) in [
            ("truncated", b"{\"lockfileVersion\":3".as_slice()),
            ("malformed", b"{\"lockfileVersion\":3,}".as_slice()),
        ] {
            let ingestion = ingestion(vec![(
                "package-lock.json",
                FileKind::NpmLock,
                bytes.to_vec(),
                4,
            )]);
            let value = build(&ingestion, MapProvider::new(&[])).await;
            assert_ne!(value["status"], "complete", "{name}");
            let parsed = value["lockfiles"][0]["parsed"]["status"]
                .as_str()
                .unwrap_or_else(|| panic!("{name} missing parse status"));
            assert!(
                parsed == "malformed" || parsed == "partial",
                "{name}: {parsed}"
            );
        }
    }

    #[tokio::test]
    async fn repeated_scan_is_byte_identical() {
        let lock = npm_lock(
            &[("demo-pkg", "1.2.3")],
            &[(
                "node_modules/demo-pkg",
                "demo-pkg",
                "1.2.3",
                Some(&public_url("demo-pkg", "1.2.3")),
            )],
        );
        let ingestion = ingestion(vec![("package-lock.json", FileKind::NpmLock, lock, 5)]);
        let first = build(&ingestion, MapProvider::new(&[("demo-pkg", MAL)])).await;
        let second = build(&ingestion, MapProvider::new(&[("demo-pkg", MAL)])).await;
        assert_eq!(first, second);
    }
}
