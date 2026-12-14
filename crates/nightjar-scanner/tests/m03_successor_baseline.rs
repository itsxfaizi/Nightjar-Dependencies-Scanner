//! Durable M03 successor differential: immutable advisory revision, independent
//! range expectations, Nightjar and OSV-Scanner comparator agreement.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use nightjar_scanner::advisory::{
    AdvisoryInput, AdvisoryRecord, AdvisoryRef, CoverageStatus, Matcher, PageQuery, ProviderError,
    PublicNpm, QueryPage,
};
use nightjar_scanner::{Ecosystem, parse_lockfile};
use serde_json::Value;

const PRIMARY: &str = "GHSA-p6mc-m468-83gw";
const SUCCESSOR_SHA256: &str = "3c0edf5556b7771a7bba4ec53f05abf701299c1916be6907b1b6671f88c51ed5";

struct Frozen(AdvisoryRecord);

impl nightjar_scanner::advisory::IntelligenceProvider for Frozen {
    fn source(&self) -> &'static str {
        "osv-successor-pinned-record"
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

fn fixture_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/m03-successor")
}

fn version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |value: &str| -> Vec<u64> {
        value
            .split('.')
            .map(|part| part.parse().expect("numeric semver component"))
            .collect()
    };
    parse(a).cmp(&parse(b))
}

#[tokio::test]
async fn successor_baseline_matches_advisory_and_comparator() {
    let root = fixture_root();
    let frozen = fs::read(root.join(format!("{PRIMARY}.json"))).unwrap();
    let record = AdvisoryRecord::decode(&frozen).unwrap();
    assert_eq!(record.reference().id, PRIMARY);

    let advisory: Value = serde_json::from_slice(&frozen).unwrap();
    let lodash = advisory["affected"]
        .as_array()
        .expect("advisory affected array")
        .iter()
        .find(|entry| {
            entry["package"]["ecosystem"] == "npm" && entry["package"]["name"] == "lodash"
        })
        .expect("advisory lodash entry");
    let range = lodash["ranges"]
        .as_array()
        .expect("lodash ranges")
        .iter()
        .find(|entry| entry["type"] == "ECOSYSTEM")
        .expect("lodash ECOSYSTEM range");
    let events = range["events"].as_array().expect("range events");
    let introduced = events
        .iter()
        .find_map(|event| event["introduced"].as_str())
        .expect("introduced event");
    let fixed = events
        .iter()
        .find_map(|event| event["fixed"].as_str())
        .expect("fixed event");
    assert_eq!(introduced, "3.7.0");
    assert_eq!(fixed, "4.17.19");
    assert!(version_cmp("4.17.18", introduced).is_ge());
    assert!(version_cmp("4.17.18", fixed).is_lt());
    assert!(version_cmp("4.17.19", fixed).is_ge());

    let lower = parse_lockfile(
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
                    report: &lower,
                },
                AdvisoryInput {
                    lockfile: "boundary/package-lock.json",
                    report: &boundary,
                },
            ],
            &public,
        )
        .await;

    let actual: BTreeSet<(String, String, String)> = report
        .packages
        .iter()
        .filter(|package| package.query.is_some())
        .flat_map(|package| {
            assert_eq!(
                package.status,
                CoverageStatus::Queried,
                "{:?}",
                package.problems
            );
            let query = package.query.as_ref().unwrap();
            if query.version() == "4.17.19" {
                assert!(
                    package.findings.is_empty(),
                    "fixed boundary 4.17.19 must not match"
                );
            }
            for finding in &package.findings {
                assert_eq!(finding.fixed_versions, ["4.17.19"]);
                assert_eq!(finding.records.len(), 1);
                assert_eq!(finding.records[0].sha256, SUCCESSOR_SHA256);
            }
            package
                .findings
                .iter()
                .map(|finding| {
                    (
                        query.name().to_string(),
                        query.version().to_string(),
                        finding.id.as_str().to_string(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(
        actual,
        BTreeSet::from([(
            "lodash".to_string(),
            "4.17.18".to_string(),
            PRIMARY.to_string()
        )])
    );

    let comparator: Value =
        serde_json::from_slice(&fs::read(root.join("comparator.json")).unwrap()).unwrap();
    let comparator_actual: BTreeSet<(String, String, String)> = comparator["results"]
        .as_array()
        .expect("comparator results")
        .iter()
        .flat_map(|result| result["packages"].as_array().unwrap())
        .flat_map(|entry| {
            entry["vulnerabilities"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|vulnerability| {
                    (
                        entry["package"]["name"].as_str().unwrap().to_string(),
                        entry["package"]["version"].as_str().unwrap().to_string(),
                        vulnerability["id"].as_str().unwrap().to_string(),
                    )
                })
        })
        .collect();
    assert_eq!(comparator_actual, actual);
    assert_eq!(
        comparator_actual,
        BTreeSet::from([(
            "lodash".to_string(),
            "4.17.18".to_string(),
            PRIMARY.to_string()
        )])
    );

    println!(
        "M03 successor: {actual:?}; fixed boundary 4.17.19 unaffected; loose/ZIP verified by scripts/m03_successor_verify.py"
    );
}
