use nightjar_scanner::{
    DependencyKind, Ecosystem, ManifestInput, ParseIssueKind, ParseStatus, SourceKind,
    parse_lockfile,
};

const CARGO: &str = include_str!("fixtures/m02/cargo.lock");
const MANIFEST: &str = include_str!("fixtures/m02/Cargo.toml.txt");
const NPM: &str = include_str!("fixtures/m02/package-lock.json");

#[test]
fn cargo_lock_versions_preserve_exact_occurrences_and_manifest_aliases() {
    for lock_version in [3, 4] {
        let lock = CARGO.replacen("version = 4", &format!("version = {lock_version}"), 1);
        let report = parse_lockfile(
            Ecosystem::Cargo,
            lock.as_bytes(),
            &[ManifestInput {
                path: "Cargo.toml",
                bytes: MANIFEST.as_bytes(),
            }],
        );
        assert_eq!(report.status, ParseStatus::Valid, "{:?}", report.issues);
        assert_eq!(report.version, Some(lock_version));
        assert_eq!(report.packages.len(), 6);
        let packages: Vec<_> = report
            .packages
            .iter()
            .map(|package| {
                (
                    package.name.as_deref().unwrap(),
                    package.version.as_deref().unwrap(),
                    package.source.kind,
                    package.purl.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            packages,
            [
                ("app", "0.1.0", SourceKind::Local, None),
                ("git-crate", "0.1.0", SourceKind::Git, None),
                ("local", "0.1.0", SourceKind::Local, None),
                (
                    "shared",
                    "1.0.0",
                    SourceKind::CratesIo,
                    Some("pkg:cargo/shared@1.0.0")
                ),
                ("shared", "1.0.0", SourceKind::Registry, None),
                (
                    "shared",
                    "2.0.0",
                    SourceKind::CratesIo,
                    Some("pkg:cargo/shared@2.0.0")
                ),
            ]
        );
        let app = &report.packages[0];
        assert_eq!(app.dependencies.len(), 5);
        for dependency in &app.dependencies {
            let target = dependency.target.as_ref().unwrap();
            assert!(report.packages.iter().any(|package| &package.id == target));
        }
        let manifest = &report.manifests[0];
        assert!(manifest.version_inherited);
        assert_eq!(manifest.version.as_deref(), Some("0.1.0"));
        let workspace = manifest.workspace.as_ref().unwrap();
        assert_eq!(workspace.members, ["crates/*"]);
        assert_eq!(workspace.exclude, ["crates/excluded"]);
        let alias = manifest
            .dependencies
            .iter()
            .find(|dep| dep.name == "optional-alias")
            .unwrap();
        assert_eq!(alias.package.as_deref(), Some("shared"));
        assert_eq!(alias.optional, Some(true));
        assert_eq!(alias.condition.as_deref(), Some("cfg(unix)"));
        assert!(alias.target.is_none());
        assert!(
            manifest
                .dependencies
                .iter()
                .any(|dep| dep.name == "shared-alias"
                    && dep.kind == DependencyKind::Workspace
                    && dep.package.as_deref() == Some("shared"))
        );
    }
}

#[test]
fn cargo_does_not_guess_ambiguous_ids_or_emit_credentials() {
    let lock = CARGO.replace(
        "shared 1.0.0 (registry+https://github.com/rust-lang/crates.io-index)",
        "shared 1.0.0",
    );
    let report = parse_lockfile(Ecosystem::Cargo, lock.as_bytes(), &[]);
    assert_eq!(report.status, ParseStatus::Partial);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.kind == ParseIssueKind::UnresolvedDependency)
    );
    assert!(
        report.packages[0]
            .dependencies
            .iter()
            .any(|dep| dep.name == "shared" && dep.target.is_none())
    );

    let lock = CARGO.replace(
        "https://registry.invalid",
        "https://credential:secret@example.invalid",
    );
    let report = parse_lockfile(Ecosystem::Cargo, lock.as_bytes(), &[]);
    assert_eq!(report.status, ParseStatus::Partial);
    assert!(
        !serde_json::to_string(&report)
            .unwrap()
            .contains("credential:secret")
    );
}

#[test]
fn npm_versions_keep_aliases_links_and_hoisted_vs_nested_occurrences() {
    for lock_version in [2, 3] {
        let mut doc: serde_json::Value = serde_json::from_str(NPM).unwrap();
        doc["lockfileVersion"] = lock_version.into();
        if lock_version == 2 {
            doc["dependencies"] = serde_json::json!({"legacy-only":{"version":"9.0.0"}});
        }
        let lock = serde_json::to_vec(&doc).unwrap();
        let report = parse_lockfile(
            Ecosystem::Npm,
            &lock,
            &[ManifestInput {
                path: "package.json",
                bytes: br#"{"name":"m02-fixture","version":"1.0.0","workspaces":["packages/*"]}"#,
            }],
        );
        assert_eq!(report.status, ParseStatus::Valid, "{:?}", report.issues);
        assert_eq!(report.version, Some(lock_version));
        assert_eq!(report.packages.len(), 9);
        let package = |id| {
            report
                .packages
                .iter()
                .find(|package| package.id == id)
                .unwrap()
        };
        let target = |id, name| {
            package(id)
                .dependencies
                .iter()
                .find(|dep| dep.name == name)
                .unwrap()
        };
        let alias = package("node_modules/alias");
        assert_eq!(alias.install_name.as_deref(), Some("alias"));
        assert_eq!(alias.name.as_deref(), Some("@scope/real"));
        assert_eq!(alias.purl.as_deref(), Some("pkg:npm/%40scope/real@1.0.0"));
        let requested_alias = target("", "alias");
        assert_eq!(
            requested_alias.target.as_deref(),
            Some("node_modules/alias")
        );
        assert_eq!(requested_alias.package.as_deref(), Some("@scope/real"));
        assert_eq!(
            target("", "shared").target.as_deref(),
            Some("node_modules/shared")
        );
        assert_eq!(
            target("node_modules/alias", "shared").target.as_deref(),
            Some("node_modules/alias/node_modules/shared")
        );
        let peer = target("node_modules/alias", "peer");
        assert_eq!(peer.kind, DependencyKind::Peer);
        assert_eq!(peer.optional, Some(true));
        assert!(peer.target.is_none());
        assert_eq!(
            package("node_modules/local").link_target.as_deref(),
            Some("packages/local")
        );
        assert_eq!(package("packages/local").source.kind, SourceKind::Local);
        assert_eq!(package("node_modules/optional-pkg").optional, Some(true));
        assert_eq!(package("node_modules/git-pkg").source.kind, SourceKind::Git);
        assert!(package("node_modules/mirror").purl.is_none());
        assert_eq!(
            report.manifests[0].workspace.as_ref().unwrap().members,
            ["packages/*"]
        );
    }
}

#[test]
fn parsing_states_and_resource_limits_are_distinct() {
    for (eco, malformed, unsupported, valid) in [
        (Ecosystem::Cargo, "version = 'wrong'", "version = 5", CARGO),
        (
            Ecosystem::Npm,
            r#"{"lockfileVersion":3,"packages":[]}"#,
            r#"{"lockfileVersion":1}"#,
            NPM,
        ),
    ] {
        assert_eq!(
            parse_lockfile(eco, malformed.as_bytes(), &[]).status,
            ParseStatus::Malformed
        );
        assert_eq!(
            parse_lockfile(eco, unsupported.as_bytes(), &[]).status,
            ParseStatus::Unsupported
        );
        let oversized = vec![b'x'; 2 * 1024 * 1024 + 1];
        let result = parse_lockfile(eco, &oversized, &[]);
        assert_eq!(result.status, ParseStatus::Partial);
        assert_eq!(result.issues[0].kind, ParseIssueKind::InputLimit);
        assert!(result.packages.is_empty());
        let first = serde_json::to_vec(&parse_lockfile(eco, valid.as_bytes(), &[])).unwrap();
        let second = serde_json::to_vec(&parse_lockfile(eco, valid.as_bytes(), &[])).unwrap();
        assert_eq!(first, second);
    }
}

#[test]
fn cargo_package_limit_does_not_return_arbitrary_prefix() {
    let mut lock = String::from("version = 4\n");
    for index in 0..25_001 {
        use std::fmt::Write as _;
        writeln!(lock, "[[package]]\nname=\"x{index}\"\nversion=\"1.0.0\"").unwrap();
    }
    let parsed = parse_lockfile(Ecosystem::Cargo, lock.as_bytes(), &[]);
    assert_eq!(parsed.status, ParseStatus::Partial);
    assert_eq!(parsed.issues[0].kind, ParseIssueKind::PackageLimit);
    assert!(parsed.packages.is_empty());
}

#[test]
fn npm_rejects_duplicate_keys_and_does_not_promote_mismatched_tarballs() {
    let dup = br#"{"lockfileVersion":3,"packages":{"":{},"":{}}}"#;
    assert_eq!(
        parse_lockfile(Ecosystem::Npm, dup, &[]).status,
        ParseStatus::Malformed
    );
    let lock = br#"{
        "lockfileVersion":3,
        "packages":{
            "":{"dependencies":{"one":"1.0.0","two":"1.0.0","three":"1.0.0"}},
            "node_modules/one":{"version":"1.0.0","resolved":"https://registry.npmjs.org/one/-/one-1.0.0-extra.tgz"},
            "node_modules/two":{"version":"1.0.0","resolved":"https://registry.npmjs.org.example.invalid/two/-/two-1.0.0.tgz"},
            "node_modules/three":{"version":"1.0.0"}
        }
    }"#;
    let report = parse_lockfile(Ecosystem::Npm, lock, &[]);
    assert_eq!(report.status, ParseStatus::Partial);
    assert!(report.packages.iter().all(|package| package.purl.is_none()));
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.kind == ParseIssueKind::UnknownOrigin)
    );
}

#[test]
fn malformed_manifest_fields_surface_as_partial() {
    let report = parse_lockfile(Ecosystem::Npm, NPM.as_bytes(), &[ManifestInput {
        path: "package.json",
        bytes: br#"{"name":5,"version":[],"workspaces":{},"dependencies":[],"devDependencies":{"x":4}}"#,
    }]);
    assert_eq!(report.status, ParseStatus::Partial);
    assert_eq!(report.packages.len(), 9);
    assert_eq!(
        report
            .issues
            .iter()
            .filter(|issue| issue.kind == ParseIssueKind::MalformedManifest)
            .count(),
        4
    );
}

#[test]
fn cargo_redacts_raw_ref_data_without_collapsing_distinct_sources() {
    let lock = r#"
version = 4
[[package]]
name = "app"
version = "0.0.0"
dependencies = [
  "dep 1.0.0 (git+https://example.invalid/repo?rev=private-a#private-fragment)",
  "dep 1.0.0 (git+https://example.invalid/repo?rev=private-b#private-fragment)",
]
[[package]]
name = "dep"
version = "1.0.0"
source = "git+https://example.invalid/repo?rev=private-a#private-fragment"
[[package]]
name = "dep"
version = "1.0.0"
source = "git+https://example.invalid/repo?rev=private-b#private-fragment"
"#;
    let manifest = br#"[package]
name = "app"

[dependencies]
dep = { git = "https://example.invalid/repo?token=private-manifest#private-fragment" }
"#;
    let report = parse_lockfile(
        Ecosystem::Cargo,
        lock.as_bytes(),
        &[ManifestInput {
            path: "Cargo.toml",
            bytes: manifest,
        }],
    );
    assert_eq!(report.status, ParseStatus::Valid, "{:?}", report.issues);
    assert_eq!(report.packages.len(), 3);
    assert_eq!(report.packages[0].dependencies.len(), 2);
    assert_ne!(
        report.packages[0].dependencies[0].target,
        report.packages[0].dependencies[1].target
    );
    assert!(!serde_json::to_string(&report).unwrap().contains("private-"));

    let ssh = lock.replace(
        "https://example.invalid",
        "ssh://private-user@example.invalid",
    );
    let report = parse_lockfile(Ecosystem::Cargo, ssh.as_bytes(), &[]);
    assert_eq!(report.status, ParseStatus::Valid);
    let encoded = serde_json::to_string(&report).unwrap();
    assert!(encoded.contains("git+ssh://example.invalid"));
    assert!(!encoded.contains("private-"));
}

#[test]
fn deep_json_and_too_many_manifests_are_bounded() {
    let deep = format!(
        "{{\"lockfileVersion\":3,\"packages\":{{}},\"ignored\":{}0{}}}",
        "[".repeat(256),
        "]".repeat(256)
    );
    assert_eq!(
        parse_lockfile(Ecosystem::Npm, deep.as_bytes(), &[]).status,
        ParseStatus::Malformed
    );
    let contexts = [ManifestInput {
        path: "Cargo.toml",
        bytes: b"",
    }; 9];
    let report = parse_lockfile(Ecosystem::Cargo, CARGO.as_bytes(), &contexts);
    assert_eq!(report.status, ParseStatus::Partial);
    assert!(report.manifests.is_empty());
    assert_eq!(report.packages.len(), 6);
    assert_eq!(report.issues[0].kind, ParseIssueKind::InputLimit);
}

#[test]
fn relationship_limit_remains_visible_after_diagnostics_fill() {
    use std::fmt::Write as _;
    let mut lock =
        String::from(r#"{"lockfileVersion":3,"packages":{"":{"dependencies":{"first":"1""#);
    for index in 0..100_000 {
        write!(lock, ",\"x{index}\":\"1\"").unwrap();
    }
    lock.push_str("}}}}");
    let report = parse_lockfile(Ecosystem::Npm, lock.as_bytes(), &[]);
    assert_eq!(report.status, ParseStatus::Partial);
    assert_eq!(report.packages[0].dependencies.len(), 100_000);
    assert_eq!(report.issues.len(), 64);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.kind == ParseIssueKind::RelationshipLimit)
    );
}

#[test]
fn npm_omitted_registry_url_keeps_identity_separate_from_origin() {
    let lock = br#"{"lockfileVersion":3,"packages":{
       "node_modules/bundled":{"version":"1.2.3","inBundle":true},
       "node_modules/ordinary":{"version":"2.0.0"},
       "node_modules/unknown-version":{"inBundle":true}
    }}"#;
    let report = parse_lockfile(Ecosystem::Npm, lock, &[]);
    assert_eq!(report.status, ParseStatus::Partial);
    for (package, name, version, bundled) in [
        (&report.packages[0], "bundled", Some("1.2.3"), Some(true)),
        (&report.packages[1], "ordinary", Some("2.0.0"), None),
        (&report.packages[2], "unknown-version", None, Some(true)),
    ] {
        assert_eq!(package.name.as_deref(), Some(name));
        assert_eq!(package.version.as_deref(), version);
        assert_eq!(package.bundled, bundled);
        assert_eq!(package.source.kind, SourceKind::Unknown);
        assert!(package.purl.is_none());
    }
    assert_eq!(
        report
            .issues
            .iter()
            .filter(|issue| issue.kind == ParseIssueKind::UnknownOrigin)
            .count(),
        3
    );
}
