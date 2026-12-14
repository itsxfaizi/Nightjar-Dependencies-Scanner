//! Offline metadata checks against the pinned OpenSSF MAL record.
use std::sync::{Arc, Mutex};
use std::{collections::BTreeSet, fs, path::PathBuf};

use nightjar_scanner::advisory::{
    AdvisoryInput, AdvisoryRecord, AdvisoryRef, AffectedBy, CoverageStatus, FindingCategory,
    IntelligenceProvider, Matcher, PageQuery, ProviderError, PublicNpm, QueryPage,
};
use nightjar_scanner::graph::{GraphInput, build_graph};
use nightjar_scanner::{Ecosystem, SourceKind, parse_lockfile};
use serde_json::json;

const RAW: &[u8] = include_bytes!("fixtures/m05/MAL-2025-48401.json");
const NAME: &str = "supplychain-firewall-benchmark-hello";

struct Pinned {
    record: AdvisoryRecord,
    calls: Arc<Mutex<Vec<(String, String)>>>,
}

impl Pinned {
    fn new() -> Self {
        Self {
            record: AdvisoryRecord::decode(RAW).unwrap(),
            calls: Arc::default(),
        }
    }
}

impl IntelligenceProvider for Pinned {
    fn source(&self) -> &'static str {
        "pinned-openssf"
    }
    async fn query_page(&self, queries: &[PageQuery]) -> Result<Vec<QueryPage>, ProviderError> {
        let mut calls = self.calls.lock().unwrap();
        Ok(queries
            .iter()
            .map(|q| {
                calls.push((q.package.name().into(), q.package.version().into()));
                QueryPage {
                    advisories: vec![self.record.reference()],
                    next_page_token: None,
                }
            })
            .collect())
    }
    async fn advisory(&self, _: &AdvisoryRef) -> Result<AdvisoryRecord, ProviderError> {
        Ok(self.record.clone())
    }
}

fn lock(version: &str, duplicate: bool, resolved: bool) -> nightjar_scanner::ParseReport {
    let item = if resolved {
        json!({"name":NAME,"version":version,"resolved":format!("https://registry.npmjs.org/{NAME}/-/{NAME}-{version}.tgz")})
    } else {
        json!({"name":NAME,"version":version})
    };
    let mut packages = serde_json::Map::new();
    packages.insert(format!("node_modules/{NAME}"), item.clone());
    if duplicate {
        packages.insert(format!("node_modules/holder/node_modules/{NAME}"), item);
    }
    parse_lockfile(
        Ecosystem::Npm,
        &serde_json::to_vec(&json!({"lockfileVersion":3,"packages":packages})).unwrap(),
        &[],
    )
}

#[tokio::test]
async fn exact_release_occurrences_and_repeated_output() {
    let affected = lock("1.10.2", true, true);
    let prior = lock("1.10.1", false, true);
    let provider = Pinned::new();
    let calls = Arc::clone(&provider.calls);
    let mut matcher = Matcher::new(provider);
    let public = PublicNpm::from([
        (NAME.into(), "1.10.2".into()),
        (NAME.into(), "1.10.1".into()),
    ]);
    let inputs = [
        AdvisoryInput {
            lockfile: "a/package-lock.json",
            report: &affected,
        },
        AdvisoryInput {
            lockfile: "b/package-lock.json",
            report: &prior,
        },
    ];
    let first = matcher.scan(&inputs, &public).await;
    let second = matcher.scan(&inputs, &public).await;
    assert_eq!(
        serde_json::to_vec(&first).unwrap(),
        serde_json::to_vec(&second).unwrap()
    );
    let current = first
        .packages
        .iter()
        .find(|p| p.query.as_ref().is_some_and(|q| q.version() == "1.10.2"))
        .unwrap();
    assert_eq!(current.status, CoverageStatus::Queried);
    assert_eq!(current.locations.len(), 2);
    assert_eq!(current.findings.len(), 1);
    let finding = &current.findings[0];
    assert_eq!(finding.category, FindingCategory::PublishedMalware);
    assert_eq!(finding.id, "MAL-2025-48401");
    assert!(finding.fixed_versions.is_empty());
    assert_eq!(
        finding.records[0].sha256,
        "9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6"
    );
    assert_eq!(
        finding.records[0].affected_by,
        [AffectedBy::ListedVersion {
            version: "1.10.2".into()
        }]
    );
    let older = first
        .packages
        .iter()
        .find(|p| p.query.as_ref().is_some_and(|q| q.version() == "1.10.1"))
        .unwrap();
    assert_eq!(older.status, CoverageStatus::Queried);
    assert!(older.findings.is_empty());
    assert_eq!(calls.lock().unwrap().len(), 2);
    let graph = build_graph(
        &[
            GraphInput {
                lockfile: "a/package-lock.json",
                report: &affected,
            },
            GraphInput {
                lockfile: "b/package-lock.json",
                report: &prior,
            },
        ],
        &first,
    );
    assert_eq!(graph.affected.len(), 2);
    for affected in &graph.affected {
        let node = &graph.nodes[affected.node];
        assert_eq!(node.lockfile, "a/package-lock.json");
        assert_eq!(node.package.version.as_deref(), Some("1.10.2"));
        assert_eq!(affected.advisory_ids, ["MAL-2025-48401"]);
    }
}

#[tokio::test]
async fn unknown_origin_does_not_leave_process() {
    let report = lock("1.10.2", false, false);
    assert_eq!(report.packages[0].source.kind, SourceKind::Unknown);
    let provider = Pinned::new();
    let calls = Arc::clone(&provider.calls);
    let result = Matcher::new(provider)
        .scan(
            &[AdvisoryInput {
                lockfile: "package-lock.json",
                report: &report,
            }],
            &PublicNpm::from([(NAME.into(), "1.10.2".into())]),
        )
        .await;
    assert_eq!(result.packages[0].status, CoverageStatus::Skipped);
    assert!(calls.lock().unwrap().is_empty());
}

#[tokio::test]
#[ignore = "requires controlled OSV-Scanner offline corpus; see M05 record"]
async fn same_record_agrees_with_offline_osv_scanner() {
    let root = PathBuf::from(std::env::var_os("NIGHTJAR_M05_CORPUS").expect("M05 corpus path"));
    let reports: Vec<_> = ["affected", "prior"]
        .iter()
        .map(|part| {
            parse_lockfile(
                Ecosystem::Npm,
                &fs::read(root.join(part).join("package-lock.json")).unwrap(),
                &[],
            )
        })
        .collect();
    let inputs: Vec<_> = ["affected", "prior"]
        .iter()
        .zip(&reports)
        .map(|(part, report)| AdvisoryInput {
            lockfile: part,
            report,
        })
        .collect();
    let public = PublicNpm::from([
        (NAME.into(), "1.10.2".into()),
        (NAME.into(), "1.10.1".into()),
    ]);
    let report = Matcher::new(Pinned::new()).scan(&inputs, &public).await;
    let actual: BTreeSet<_> = report
        .packages
        .iter()
        .filter_map(|p| p.query.as_ref().map(|q| (p, q)))
        .flat_map(|(p, q)| {
            p.findings
                .iter()
                .filter(|f| f.category == FindingCategory::PublishedMalware)
                .map(move |f| (q.name().to_owned(), q.version().to_owned(), f.id.clone()))
        })
        .collect();
    let comparator: serde_json::Value =
        serde_json::from_slice(&fs::read(root.join("comparator.json")).unwrap()).unwrap();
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
    assert_eq!(
        actual,
        BTreeSet::from([(NAME.into(), "1.10.2".into(), "MAL-2025-48401".into())])
    );
}
