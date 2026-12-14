//! Explicit opt-in OSV evidence checks. Ordinary tests never contact a provider.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use nightjar_scanner::advisory::{
    AdvisoryInput, AdvisoryRecord, AdvisoryRef, CoverageStatus, IntelligenceProvider, Matcher,
    PageQuery, ProviderError, PublicNpm, QueryPage,
};
use nightjar_scanner::{Ecosystem, parse_lockfile};
use serde_json::Value;
#[cfg(feature = "osv")]
use serde_json::json;

const PRIMARY: &str = "GHSA-p6mc-m468-83gw";

struct Frozen(AdvisoryRecord);

impl IntelligenceProvider for Frozen {
    fn source(&self) -> &'static str {
        "osv-pinned-record"
    }

    async fn query_page(&self, queries: &[PageQuery]) -> Result<Vec<QueryPage>, ProviderError> {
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

#[tokio::test]
#[ignore = "requires one frozen OSV record and trusted offline OSV-Scanner output"]
async fn same_record_agrees_with_osv_scanner() {
    let root = PathBuf::from(
        std::env::var_os("NIGHTJAR_M03_CORPUS")
            .expect("set NIGHTJAR_M03_CORPUS to the frozen corpus"),
    );
    let frozen = fs::read(root.join(format!("{PRIMARY}.json"))).unwrap();
    let record = AdvisoryRecord::decode(&frozen).unwrap();
    assert_eq!(record.reference().id, PRIMARY);
    let affected = parse_lockfile(
        Ecosystem::Npm,
        &fs::read(root.join("lower/package-lock.json")).unwrap(),
        &[],
    );
    let boundary = parse_lockfile(
        Ecosystem::Npm,
        &fs::read(root.join("boundary/package-lock.json")).unwrap(),
        &[],
    );
    let public = PublicNpm::from([
        ("lodash".into(), "4.17.18".into()),
        ("lodash".into(), "4.17.19".into()),
    ]);
    let report = Matcher::new(Frozen(record))
        .scan(
            &[
                AdvisoryInput {
                    lockfile: "lower/package-lock.json",
                    report: &affected,
                },
                AdvisoryInput {
                    lockfile: "boundary/package-lock.json",
                    report: &boundary,
                },
            ],
            &public,
        )
        .await;

    let comparator: Value =
        serde_json::from_slice(&fs::read(root.join("comparator.json")).unwrap()).unwrap();
    let expected: BTreeSet<_> = comparator["results"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|result| result["packages"].as_array().unwrap())
        .flat_map(|entry| {
            entry["vulnerabilities"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|vulnerability| {
                    (
                        entry["package"]["name"].as_str().unwrap(),
                        entry["package"]["version"].as_str().unwrap(),
                        vulnerability["id"].as_str().unwrap(),
                    )
                })
        })
        .collect();
    let mut actual = BTreeSet::new();
    for package in report
        .packages
        .iter()
        .filter(|package| package.query.is_some())
    {
        assert_eq!(
            package.status,
            CoverageStatus::Queried,
            "{:?}",
            package.problems
        );
        let query = package.query.as_ref().unwrap();
        for finding in &package.findings {
            actual.insert((query.name(), query.version(), finding.id.as_str()));
            assert_eq!(finding.fixed_versions, ["4.17.19"]);
            assert_eq!(
                finding.records[0].sha256,
                "776af84b6a0ec10872e0ccc26308f3febba55d4e31c5e024de6ad0180aa7b96d"
            );
        }
    }
    assert_eq!(actual, expected);
    assert_eq!(actual, BTreeSet::from([("lodash", "4.17.18", PRIMARY)]));
    println!("pinned comparison: {actual:?}; no match at 4.17.19");
}

#[cfg(feature = "osv")]
#[tokio::test]
#[ignore = "one bounded public OSV smoke request with full record retrieval"]
async fn live_public_osv_smoke() {
    use nightjar_scanner::advisory::Osv;
    let lock = json!({"lockfileVersion":3, "packages":{
        "node_modules/lodash":{"version":"4.17.18","resolved":"https://registry.npmjs.org/lodash/-/lodash-4.17.18.tgz"}
    }});
    let report = parse_lockfile(Ecosystem::Npm, &serde_json::to_vec(&lock).unwrap(), &[]);
    let public = PublicNpm::from([("lodash".into(), "4.17.18".into())]);
    let result = Matcher::new(Osv::new().unwrap())
        .scan(
            &[AdvisoryInput {
                lockfile: "package-lock.json",
                report: &report,
            }],
            &public,
        )
        .await;
    let result = &result.packages[0];
    assert!(
        matches!(
            result.status,
            CoverageStatus::Queried | CoverageStatus::Incomplete
        ),
        "{:?}",
        result.problems
    );
    assert!(
        result
            .findings
            .iter()
            .flat_map(|finding| &finding.records)
            .any(|record| record.id == PRIMARY),
        "{:?}",
        result.problems
    );
    println!(
        "OSV live: {:?}, {} findings, {} coverage problems, expected record {PRIMARY} present",
        result.status,
        result.findings.len(),
        result.problems.len()
    );
}
