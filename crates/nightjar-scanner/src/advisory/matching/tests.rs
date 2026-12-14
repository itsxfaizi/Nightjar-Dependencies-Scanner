use std::sync::Mutex;

use serde_json::{Value, json};

use super::*;
use crate::{Ecosystem, parse_lockfile};

const STAMP: &str = "2025-08-12T00:00:00Z";

type PageKey = (String, Option<String>);
type PageResult = Result<QueryPage, ProviderError>;

#[derive(Default)]
struct Fixture {
    pages: BTreeMap<PageKey, PageResult>,
    records: BTreeMap<String, AdvisoryRecord>,
    requests: Mutex<Vec<Vec<PageKey>>>,
    lookups: Mutex<Vec<String>>,
}

impl IntelligenceProvider for Fixture {
    fn source(&self) -> &'static str {
        "pinned-fixture"
    }

    async fn query_page(&self, queries: &[PageQuery]) -> Result<Vec<QueryPage>, ProviderError> {
        let keys: Vec<_> = queries
            .iter()
            .map(|query| (query.package.name.clone(), query.page_token.clone()))
            .collect();
        self.requests.lock().unwrap().push(keys.clone());
        keys.iter()
            .map(|key| {
                self.pages
                    .get(key)
                    .cloned()
                    .unwrap_or(Ok(QueryPage::default()))
            })
            .collect()
    }

    async fn advisory(&self, reference: &AdvisoryRef) -> Result<AdvisoryRecord, ProviderError> {
        self.lookups.lock().unwrap().push(reference.id.clone());
        self.records
            .get(&reference.id)
            .cloned()
            .ok_or(ProviderError::NotFound)
    }
}

fn row(name: &str, version: &str) -> String {
    format!(
        "[[package]]\nname = \"{name}\"\nversion = \"{version}\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
    )
}

fn cargo(name: &str, version: &str) -> ParseReport {
    parse_lockfile(
        Ecosystem::Cargo,
        format!("version = 4\n{}", row(name, version)).as_bytes(),
        &[],
    )
}

fn input<'a>(report: &'a ParseReport, lockfile: &'a str) -> AdvisoryInput<'a> {
    AdvisoryInput { lockfile, report }
}

fn reference(id: &str) -> AdvisoryRef {
    AdvisoryRef {
        id: id.into(),
        modified: STAMP.into(),
    }
}

fn page(ids: &[&str], cursor: Option<&str>) -> QueryPage {
    QueryPage {
        advisories: ids.iter().map(|id| reference(id)).collect(),
        next_page_token: cursor.map(str::to_owned),
    }
}

fn record(id: &str, aliases: &[&str], withdrawn: Option<&str>, affected: Value) -> AdvisoryRecord {
    let mut value = json!({"id": id, "modified": STAMP, "published":"2024-01-01T00:00:00Z", "aliases": aliases, "affected": [affected]});
    if let Some(withdrawn) = withdrawn {
        value["withdrawn"] = json!(withdrawn);
    }
    AdvisoryRecord::decode(&serde_json::to_vec(&value).unwrap()).unwrap()
}

fn affected(name: &str, kind: &str, events: Value, versions: Value) -> Value {
    json!({"package":{"ecosystem":"crates.io", "name":name}, "ranges": [{"type":kind, "events":events}], "versions":versions})
}

fn fixture(record: AdvisoryRecord, name: &str) -> Fixture {
    let id = record.reference().id;
    Fixture {
        pages: BTreeMap::from([((name.into(), None), Ok(page(&[&id], None)))]),
        records: BTreeMap::from([(id, record)]),
        ..Fixture::default()
    }
}

#[tokio::test]
async fn validates_cargo_boundaries_prereleases_and_fixes() {
    let cases = [
        (
            "SEMVER",
            json!([{"fixed":"1.2.0"},{"introduced":"1.1.0-beta.2"}]),
            "1.1.0-beta.1",
            false,
            None,
        ),
        (
            "SEMVER",
            json!([{"fixed":"1.2.0"},{"introduced":"1.1.0-beta.2"}]),
            "1.1.0-beta.2+local",
            true,
            Some("1.2.0"),
        ),
        (
            "SEMVER",
            json!([{"introduced":"1.1.0-beta.2"},{"fixed":"1.2.0"}]),
            "1.2.0",
            false,
            None,
        ),
        (
            "ECOSYSTEM",
            json!([{"introduced":"0"},{"last_affected":"1.2.0"}]),
            "1.2.0",
            true,
            None,
        ),
        (
            "ECOSYSTEM",
            json!([{"introduced":"0"},{"last_affected":"1.2.0"}]),
            "1.2.1",
            false,
            None,
        ),
        (
            "SEMVER",
            json!([{"introduced":"0"},{"limit":"2.0.0"},{"limit":"1.1.0"}]),
            "1.9.0",
            true,
            None,
        ),
        (
            "SEMVER",
            json!([{"introduced":"0"},{"limit":"2.0.0"}]),
            "2.0.0",
            false,
            None,
        ),
    ];
    for (kind, events, version, expected, fixed) in cases {
        let provider = fixture(
            record(
                "TEST-RANGE",
                &[],
                None,
                affected("demo", kind, events, json!([])),
            ),
            "demo",
        );
        let report = cargo("demo", version);
        let result = Matcher::new(provider)
            .scan(&[input(&report, "Cargo.lock")], &PublicNpm::new())
            .await;
        let result = &result.packages[0];
        assert_eq!(result.status, CoverageStatus::Queried, "{version}");
        assert_eq!(!result.findings.is_empty(), expected, "{version}");
        if let Some(finding) = result.findings.first() {
            assert_eq!(finding.fixed_versions.first().map(String::as_str), fixed);
            assert_eq!(finding.records[0].sha256.len(), 64);
        }
    }
}

#[tokio::test]
async fn listed_version_preserves_confirmed_match_despite_unevaluable_range() {
    for (version, count) in [("1.0.0", 1), ("1.0.1", 0)] {
        let provider = fixture(
            record(
                "TEST-GIT",
                &[],
                None,
                affected("demo", "GIT", json!([{"introduced":"0"}]), json!(["1.0.0"])),
            ),
            "demo",
        );
        let report = cargo("demo", version);
        let result = Matcher::new(provider)
            .scan(&[input(&report, "Cargo.lock")], &PublicNpm::new())
            .await;
        let package = &result.packages[0];
        assert_eq!(package.status, CoverageStatus::Incomplete);
        assert_eq!(package.findings.len(), count);
        if let Some(finding) = package.findings.first() {
            assert!(finding.fixed_versions.is_empty());
            assert!(matches!(
                finding.records[0].affected_by[0],
                AffectedBy::ListedVersion { .. }
            ));
        }
    }
}

#[tokio::test]
async fn groups_transitive_aliases_and_occurrences_and_excludes_withdrawn() {
    let active = || {
        affected(
            "demo",
            "SEMVER",
            json!([{"introduced":"0"},{"fixed":"2.0.0"}]),
            json!([]),
        )
    };
    let mut provider = Fixture::default();
    provider.pages.insert(
        ("demo".into(), None),
        Ok(page(
            &["TEST-Z", "TEST-WITHDRAWN", "TEST-A", "TEST-M"],
            None,
        )),
    );
    for item in [
        record("TEST-Z", &["ALIAS-TWO"], None, active()),
        record("TEST-A", &["ALIAS-ONE"], None, active()),
        record("TEST-M", &["ALIAS-ONE", "ALIAS-TWO"], None, active()),
        record(
            "TEST-WITHDRAWN",
            &["ALIAS-ONE"],
            Some("2025-08-13T00:00:00Z"),
            active(),
        ),
    ] {
        provider.records.insert(item.reference().id, item);
    }
    let mut matcher = Matcher::new(provider);
    let report = cargo("demo", "1.0.0");
    let inputs = [
        input(&report, "b/Cargo.lock"),
        input(&report, "a/Cargo.lock"),
    ];
    let first = matcher.scan(&inputs, &PublicNpm::new()).await;
    let result = &first.packages[0];
    assert_eq!(result.locations.len(), 2);
    assert_eq!(result.locations[0].lockfile, "a/Cargo.lock");
    assert_eq!(result.withdrawn[0].id, "TEST-WITHDRAWN");
    assert_eq!(result.findings.len(), 1);
    let finding = &result.findings[0];
    assert_eq!(finding.id, "TEST-A");
    assert_eq!(
        finding.aliases,
        ["ALIAS-ONE", "ALIAS-TWO", "TEST-M", "TEST-Z"]
    );
    assert_eq!(finding.records.len(), 3);
    assert_eq!(finding.category, FindingCategory::Vulnerability);
    assert_eq!(finding.fixed_versions, ["2.0.0"]);
    assert_eq!(
        matcher.provider.requests.lock().unwrap().as_slice(),
        &[vec![("demo".into(), None)]]
    );
    let second = matcher.scan(&inputs, &PublicNpm::new()).await;
    assert_eq!(
        serde_json::to_vec(&first).unwrap(),
        serde_json::to_vec(&second).unwrap()
    );
    assert_eq!(matcher.provider.lookups.lock().unwrap().len(), 4);
}

#[tokio::test]
async fn never_sends_ambiguous_npm_or_private_registry_coordinates() {
    let npm = parse_lockfile(Ecosystem::Npm, br#"{"lockfileVersion":3,"packages":{
        "node_modules/missing":{"version":"1.0.0"},
        "node_modules/default-marker":{"version":"1.0.0","resolved":"https://registry.npmjs.org/default-marker/-/default-marker-1.0.0.tgz"},
        "node_modules/approved":{"version":"1.0.0","resolved":"https://registry.npmjs.org/approved/-/approved-1.0.0.tgz"},
        "node_modules/private-name":{"version":"1.0.0","resolved":"https://example.invalid/private-name/-/private-name-1.0.0.tgz"}
    }}"#, &[]);
    let cargo_raw = row("private-crate", "2.0.0").replace(
        "https://github.com/rust-lang/crates.io-index",
        "https://example.invalid/index",
    );
    let cargo = parse_lockfile(
        Ecosystem::Cargo,
        format!("version = 4\n{cargo_raw}").as_bytes(),
        &[],
    );
    let input = [
        input(&npm, "package-lock.json"),
        input(&cargo, "Cargo.lock"),
    ];
    let public = PublicNpm::from([
        ("approved".into(), "1.0.0".into()),
        ("missing".into(), "1.0.0".into()),
        ("private-name".into(), "1.0.0".into()),
    ]);
    let mut matcher = Matcher::new(Fixture::default());
    let result = matcher.scan(&input, &public).await;
    assert!(result.input_incomplete);
    assert_eq!(
        matcher.provider.requests.lock().unwrap().as_slice(),
        &[vec![("approved".into(), None)]]
    );
    assert_eq!(
        result
            .packages
            .iter()
            .filter(|package| package.status == CoverageStatus::Skipped)
            .map(|package| package.locations.len())
            .sum::<usize>(),
        4
    );
    let skipped: Vec<_> = result
        .packages
        .iter()
        .filter(|package| package.status == CoverageStatus::Skipped)
        .collect();
    assert!(skipped.iter().all(|package| package.query.is_none()));
    assert!(
        skipped
            .iter()
            .filter(|package| package.package.is_some())
            .all(|package| {
                let query = package.package.as_ref().unwrap();
                !query.name.is_empty() && !query.version.is_empty()
            })
    );
    assert!(skipped.iter().any(|package| {
        package
            .package
            .as_ref()
            .map(|query| query.name == "private-name" && query.version == "1.0.0")
            .unwrap_or(false)
    }));
    assert!(skipped.iter().any(|package| {
        package
            .package
            .as_ref()
            .map(|query| query.name == "private-crate" && query.version == "2.0.0")
            .unwrap_or(false)
    }));
}

#[tokio::test]
async fn follows_only_query_cursor_and_preserves_other_query_results() {
    let mut provider = Fixture::default();
    provider
        .pages
        .insert(("alpha".into(), None), Ok(page(&["TEST-A"], Some("next"))));
    provider.pages.insert(
        ("alpha".into(), Some("next".into())),
        Err(ProviderError::RateLimited {
            retry_after_seconds: Some(1),
        }),
    );
    let cached = record(
        "TEST-A",
        &[],
        None,
        affected("alpha", "SEMVER", json!([{"introduced":"0"}]), json!([])),
    );
    let mut matcher = Matcher::new(provider);
    matcher.records.insert(
        reference("TEST-A"),
        Cached {
            since: Instant::now(),
            value: cached,
        },
    );
    let alpha = cargo("alpha", "1.0.0");
    let beta = cargo("beta", "1.0.0");
    let result = matcher
        .scan(&[input(&alpha, "a"), input(&beta, "b")], &PublicNpm::new())
        .await;
    assert_eq!(result.packages[0].status, CoverageStatus::Incomplete);
    assert_eq!(result.packages[0].findings.len(), 1);
    assert_eq!(result.packages[1].status, CoverageStatus::Queried);
    assert_eq!(
        matcher.provider.requests.lock().unwrap()[1],
        [("alpha".into(), Some("next".into()))]
    );
    assert!(matcher.provider.lookups.lock().unwrap().is_empty());
}

#[tokio::test]
async fn expired_cache_is_not_used_on_failed_refresh() {
    let provider = fixture(
        record(
            "TEST-A",
            &[],
            None,
            affected("demo", "SEMVER", json!([{"introduced":"0"}]), json!([])),
        ),
        "demo",
    );
    let mut matcher = Matcher::new(provider);
    let report = cargo("demo", "1.0.0");
    let inputs = [input(&report, "Cargo.lock")];
    let now = Instant::now();
    assert_eq!(
        matcher
            .scan_at(&inputs, &PublicNpm::new(), now)
            .await
            .packages[0]
            .findings
            .len(),
        1
    );
    matcher
        .provider
        .pages
        .insert(("demo".into(), None), Err(ProviderError::Timeout));
    let result = matcher
        .scan_at(&inputs, &PublicNpm::new(), now + FRESH_FOR)
        .await;
    assert_eq!(result.packages[0].status, CoverageStatus::Failed);
    assert!(result.packages[0].findings.is_empty());
    assert_eq!(matcher.provider.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn revision_mismatch_never_yields_stale_match_and_forces_refresh() {
    let record = record(
        "TEST-A",
        &[],
        None,
        affected("demo", "SEMVER", json!([{"introduced":"0"}]), json!([])),
    );
    let mut provider = fixture(record, "demo");
    provider
        .pages
        .get_mut(&("demo".into(), None))
        .unwrap()
        .as_mut()
        .unwrap()
        .advisories[0]
        .modified = "2026-01-01T00:00:00Z".into();
    let mut matcher = Matcher::new(provider);
    let report = cargo("demo", "1.0.0");
    let inputs = [input(&report, "Cargo.lock")];
    let result = matcher.scan(&inputs, &PublicNpm::new()).await;
    assert_eq!(result.packages[0].status, CoverageStatus::Incomplete);
    assert!(result.packages[0].findings.is_empty());
    matcher.scan(&inputs, &PublicNpm::new()).await;
    assert_eq!(matcher.provider.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn one_failed_batch_does_not_erase_completed_batches() {
    let mut provider = Fixture::default();
    provider
        .pages
        .insert(("z-last".into(), None), Err(ProviderError::Unavailable));
    let mut bytes = String::from("version = 4\n");
    for index in 0..MAX_BATCH {
        bytes.push_str(&row(&format!("a-{index:02}"), "1.0.0"));
    }
    bytes.push_str(&row("z-last", "1.0.0"));
    let report = parse_lockfile(Ecosystem::Cargo, bytes.as_bytes(), &[]);
    let mut matcher = Matcher::new(provider);
    let result = matcher
        .scan(&[input(&report, "Cargo.lock")], &PublicNpm::new())
        .await;
    assert_eq!(
        result
            .packages
            .iter()
            .filter(|pkg| pkg.status == CoverageStatus::Queried)
            .count(),
        MAX_BATCH
    );
    assert_eq!(result.packages[MAX_BATCH].status, CoverageStatus::Failed);
    assert_eq!(
        matcher
            .provider
            .requests
            .lock()
            .unwrap()
            .iter()
            .map(Vec::len)
            .collect::<Vec<_>>(),
        [MAX_BATCH, 1]
    );
}

#[tokio::test]
async fn unrelated_candidate_does_not_imply_complete_coverage() {
    let provider = fixture(
        record(
            "TEST-OTHER",
            &[],
            None,
            affected("other", "SEMVER", json!([{"introduced":"0"}]), json!([])),
        ),
        "demo",
    );
    let report = cargo("demo", "1.0.0");
    let result = Matcher::new(provider)
        .scan(&[input(&report, "Cargo.lock")], &PublicNpm::new())
        .await;
    assert_eq!(result.packages[0].status, CoverageStatus::Incomplete);
    assert!(result.packages[0].findings.is_empty());
}

#[tokio::test]
async fn scan_deadline_interrupts_an_inflight_provider() {
    let budget = Budget {
        deadline: Instant::now() + Duration::from_millis(20),
        ..Budget::default()
    };
    let result = budget
        .run(std::future::pending::<Result<(), ProviderError>>())
        .await;
    assert_eq!(result, Err(ProviderError::Timeout));
}

#[tokio::test]
async fn alias_group_fix_must_be_outside_every_matched_record() {
    let mut provider = Fixture::default();
    provider.pages.insert(
        ("demo".into(), None),
        Ok(page(&["TEST-CORE", "TEST-IMPORT"], None)),
    );
    for (id, end) in [("TEST-CORE", "1.1.0"), ("TEST-IMPORT", "1.2.0")] {
        let record = record(
            id,
            &["ALIAS-SHARED"],
            None,
            affected(
                "demo",
                "SEMVER",
                json!([{"introduced":"0"},{"fixed":end}]),
                json!([]),
            ),
        );
        provider.records.insert(id.into(), record);
    }
    let report = cargo("demo", "1.0.0");
    let result = Matcher::new(provider)
        .scan(&[input(&report, "Cargo.lock")], &PublicNpm::new())
        .await;
    assert_eq!(result.packages[0].findings[0].fixed_versions, ["1.2.0"]);
}

#[tokio::test]
async fn aliased_record_disagreement_is_visible_and_withholds_fix() {
    let mut provider = Fixture::default();
    provider
        .pages
        .insert(("demo".into(), None), Ok(page(&["TEST-A", "TEST-B"], None)));
    for (id, end) in [("TEST-A", "1.1.0"), ("TEST-B", "1.0.0")] {
        let item = record(
            id,
            &["ALIAS-SHARED"],
            None,
            affected(
                "demo",
                "SEMVER",
                json!([{"introduced":"0"},{"fixed":end}]),
                json!([]),
            ),
        );
        provider.records.insert(id.into(), item);
    }
    let report = cargo("demo", "1.0.0");
    let result = Matcher::new(provider)
        .scan(&[input(&report, "Cargo.lock")], &PublicNpm::new())
        .await;
    let coverage = &result.packages[0];
    assert_eq!(coverage.status, CoverageStatus::Incomplete);
    assert!(
        coverage
            .problems
            .contains(&CoverageProblem::AliasDisagreement("TEST-B".into()))
    );
    assert_eq!(coverage.findings[0].id, "TEST-A");
    assert!(coverage.findings[0].fixed_versions.is_empty());
}

#[tokio::test]
async fn malware_aliases_withdrawal_and_unknown_scope_do_not_imply_a_fix() {
    let mut provider = Fixture::default();
    provider.pages.insert(
        ("demo".into(), None),
        Ok(page(
            &[
                "MAL-A",
                "MAL-B",
                "MAL-UNKNOWN",
                "MAL-WITHDRAWN",
                "TEST-VULN",
            ],
            None,
        )),
    );
    let active = || {
        affected(
            "demo",
            "SEMVER",
            json!([{"introduced":"0"},{"fixed":"2.0.0"}]),
            json!([]),
        )
    };
    for item in [
        record("MAL-A", &["SAME-MAL"], None, active()),
        record("MAL-B", &["SAME-MAL"], None, active()),
        record(
            "MAL-UNKNOWN",
            &[],
            None,
            json!({"package":{"ecosystem":"crates.io","name":"demo"}}),
        ),
        record("MAL-WITHDRAWN", &[], Some("2025-08-13T00:00:00Z"), active()),
        record("TEST-VULN", &[], None, active()),
    ] {
        provider.records.insert(item.reference().id, item);
    }
    let report = cargo("demo", "1.0.0");
    let result = Matcher::new(provider)
        .scan(&[input(&report, "Cargo.lock")], &PublicNpm::new())
        .await;
    let coverage = &result.packages[0];
    assert_eq!(coverage.status, CoverageStatus::Incomplete);
    assert!(
        coverage
            .problems
            .contains(&CoverageProblem::UnevaluableRecord("MAL-UNKNOWN".into()))
    );
    assert_eq!(coverage.withdrawn, [reference("MAL-WITHDRAWN")]);
    assert_eq!(coverage.findings.len(), 2);
    let malware = coverage
        .findings
        .iter()
        .find(|f| f.category == FindingCategory::PublishedMalware)
        .unwrap();
    assert_eq!(
        malware
            .records
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["MAL-A", "MAL-B"]
    );
    assert!(malware.fixed_versions.is_empty());
    let vulnerability = coverage
        .findings
        .iter()
        .find(|f| f.category == FindingCategory::Vulnerability)
        .unwrap();
    assert_eq!(vulnerability.records.len(), 1);
    assert!(vulnerability.fixed_versions.is_empty());
}

#[tokio::test]
async fn malware_with_fixed_boundary_still_has_no_remediation_claim() {
    let provider = fixture(
        record(
            "MAL-A",
            &[],
            None,
            affected(
                "demo",
                "SEMVER",
                json!([{"introduced":"0"},{"fixed":"2.0.0"}]),
                json!([]),
            ),
        ),
        "demo",
    );
    let report = cargo("demo", "1.0.0");
    let result = Matcher::new(provider)
        .scan(&[input(&report, "Cargo.lock")], &PublicNpm::new())
        .await;
    let coverage = &result.packages[0];
    assert_eq!(coverage.status, CoverageStatus::Queried);
    assert_eq!(
        coverage.findings[0].category,
        FindingCategory::PublishedMalware
    );
    assert!(coverage.findings[0].fixed_versions.is_empty());
}

#[tokio::test]
async fn one_sided_malware_alias_import_stays_one_uncured_finding() {
    let mut provider = Fixture::default();
    provider.pages.insert(
        ("demo".into(), None),
        Ok(page(&["MAL-A", "IMPORT-X", "TEST-OTHER"], None)),
    );
    let active = || {
        affected(
            "demo",
            "SEMVER",
            json!([{"introduced":"0"},{"fixed":"2.0.0"}]),
            json!([]),
        )
    };
    for item in [
        record("MAL-A", &["IMPORT-X"], None, active()),
        record("IMPORT-X", &[], None, active()),
        record("TEST-OTHER", &[], None, active()),
    ] {
        provider.records.insert(item.reference().id, item);
    }
    let report = cargo("demo", "1.0.0");
    let result = Matcher::new(provider)
        .scan(&[input(&report, "Cargo.lock")], &PublicNpm::new())
        .await;
    let findings = &result.packages[0].findings;
    assert_eq!(findings.len(), 2);
    let malware = findings
        .iter()
        .find(|f| f.category == FindingCategory::PublishedMalware)
        .unwrap();
    assert_eq!(
        malware
            .records
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["IMPORT-X", "MAL-A"]
    );
    assert!(malware.records.iter().all(|r| r.sha256.len() == 64));
    assert!(malware.fixed_versions.is_empty());
    let other = findings
        .iter()
        .find(|f| f.category == FindingCategory::Vulnerability)
        .unwrap();
    assert_eq!(other.id, "TEST-OTHER");
    assert_eq!(other.fixed_versions, ["2.0.0"]);
}
