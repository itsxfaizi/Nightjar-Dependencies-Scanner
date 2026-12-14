use std::collections::BTreeSet;

use nightjar_scanner::advisory::{
    AdvisoryReport, CoverageStatus, Finding, Occurrence, PackageCoverage, PackageQuery,
};
use nightjar_scanner::graph::{EdgeResolution, GraphInput, GraphIssue, RootEvidence, build_graph};
use nightjar_scanner::{
    Dependency, DependencyKind, Ecosystem, ManifestContext, Package, ParseReport, ParseStatus,
    Source, SourceKind, WorkspaceContext,
};

fn package(id: &str, name: &str, deps: &[(&str, Option<&str>)]) -> Package {
    Package {
        id: id.into(),
        name: Some(name.into()),
        version: Some("1.0.0".into()),
        source: Source {
            kind: SourceKind::Local,
            reference: None,
        },
        dependencies: deps
            .iter()
            .map(|(name, target)| Dependency {
                name: (*name).into(),
                target: target.map(str::to_owned),
                kind: DependencyKind::Locked,
                ..Dependency::default()
            })
            .collect(),
        ..Package::default()
    }
}
fn mk_report(packages: Vec<Package>, manifests: Vec<ManifestContext>) -> ParseReport {
    ParseReport {
        ecosystem: Ecosystem::Npm,
        status: ParseStatus::Valid,
        version: Some(3),
        packages,
        manifests,
        issues: vec![],
        omitted_issues: 0,
    }
}
fn mk_cargo_report(packages: Vec<Package>, manifests: Vec<ManifestContext>) -> ParseReport {
    ParseReport {
        ecosystem: Ecosystem::Cargo,
        status: ParseStatus::Valid,
        version: Some(3),
        packages,
        manifests,
        issues: vec![],
        omitted_issues: 0,
    }
}
fn cargo_package(id: &str, name: &str, version: &str, deps: &[(&str, Option<&str>)]) -> Package {
    let mut pkg = package(id, name, deps);
    pkg.version = Some(version.into());
    pkg
}
fn empty_advisories() -> AdvisoryReport {
    AdvisoryReport {
        provider: "test",
        packages: vec![],
        input_incomplete: false,
    }
}

fn affected(lockfile: &str, package_id: &str, name: &str, version: &str) -> AdvisoryReport {
    AdvisoryReport {
        provider: "test",
        input_incomplete: false,
        packages: vec![PackageCoverage {
            status: CoverageStatus::Queried,
            query: Some(PackageQuery::new(Ecosystem::Npm, name, version)),
            package: None,
            locations: vec![Occurrence {
                lockfile: lockfile.into(),
                package_id: package_id.into(),
            }],
            skip_reason: None,
            problems: BTreeSet::new(),
            withdrawn: vec![],
            findings: vec![Finding {
                category: nightjar_scanner::advisory::FindingCategory::Vulnerability,
                id: "GHSA-test-0001".into(),
                aliases: vec![],
                records: vec![],
                fixed_versions: vec![],
            }],
        }],
    }
}

// Frozen expected shape: root→alias-a→shared and root→alias-b→shared retain four
// directed edges, two shortest paths, and the aliases' original target evidence.
#[test]
fn diamond_preserves_edges_and_roots() {
    let report = mk_report(
        vec![
            package(
                "",
                "app",
                &[("renamed-a", Some("a")), ("renamed-b", Some("b"))],
            ),
            package("a", "alias-a", &[("shared", Some("shared"))]),
            package("b", "alias-b", &[("shared", Some("shared"))]),
            package("shared", "shared", &[]),
        ],
        vec![],
    );
    let graph = build_graph(
        &[GraphInput {
            lockfile: "package-lock.json",
            report: &report,
        }],
        &affected("package-lock.json", "shared", "shared", "1.0.0"),
    );
    assert_eq!(graph.nodes.len(), 4);
    assert_eq!(graph.edges.len(), 4);
    assert_eq!(graph.roots.len(), 1);
    assert_eq!(graph.roots[0].evidence, RootEvidence::NpmLockfileRoot);
    assert!(
        graph
            .edges
            .iter()
            .all(|e| e.resolution == EdgeResolution::Resolved)
    );
    assert_eq!(
        graph
            .nodes
            .iter()
            .find(|n| n.package.id == "a")
            .unwrap()
            .package
            .name
            .as_deref(),
        Some("alias-a")
    );
    assert_eq!(graph.paths.len(), 2);
    let shared = graph
        .nodes
        .iter()
        .find(|n| n.package.id == "shared")
        .unwrap()
        .index;
    let root = graph.roots[0].node;
    let a = graph
        .nodes
        .iter()
        .find(|n| n.package.id == "a")
        .unwrap()
        .index;
    let b = graph
        .nodes
        .iter()
        .find(|n| n.package.id == "b")
        .unwrap()
        .index;
    let edge = |from: usize, to: usize| {
        graph
            .edges
            .iter()
            .find(|e| e.from == from && e.to == Some(to))
            .unwrap()
    };
    assert_eq!(edge(root, a).evidence.name, "renamed-a");
    assert_eq!(edge(root, b).evidence.name, "renamed-b");
    assert_eq!(edge(a, shared).evidence.name, "shared");
    assert_eq!(edge(b, shared).evidence.name, "shared");
    assert!(
        graph
            .paths
            .iter()
            .all(|p| p.node == shared && p.nodes.len() == 3)
    );
    let mut aliases: Vec<usize> = graph.paths.iter().map(|p| p.nodes[1]).collect();
    aliases.sort_unstable();
    aliases.dedup();
    assert_eq!(aliases.len(), 2);
}

#[test]
fn cargo_manifest_rename_is_preserved() {
    let root = cargo_package(
        "fixture-app 0.3.0",
        "fixture-app",
        "0.3.0",
        &[("fixture-lib", Some("fixture-lib 0.3.0"))],
    );
    let target = cargo_package("fixture-lib 0.3.0", "fixture-lib", "0.3.0", &[]);
    let root_manifest = ManifestContext {
        path: "Cargo.toml".into(),
        name: Some("fixture-app".into()),
        version: Some("0.3.0".into()),
        workspace: Some(WorkspaceContext {
            package_version: Some("0.3.0".into()),
            ..Default::default()
        }),
        dependencies: vec![Dependency {
            name: "renamed".into(),
            package: Some("fixture-lib".into()),
            source: Some("path:crates/local".into()),
            kind: DependencyKind::Normal,
            ..Dependency::default()
        }],
        ..ManifestContext::default()
    };
    let target_manifest = ManifestContext {
        path: "crates/local/Cargo.toml".into(),
        name: Some("fixture-lib".into()),
        version_inherited: true,
        ..ManifestContext::default()
    };
    let report = mk_cargo_report(vec![root, target], vec![root_manifest, target_manifest]);
    let graph = build_graph(
        &[GraphInput {
            lockfile: "Cargo.lock",
            report: &report,
        }],
        &empty_advisories(),
    );
    let root_node = graph
        .nodes
        .iter()
        .find(|n| n.package.id == "fixture-app 0.3.0")
        .unwrap()
        .index;
    let target_node = graph
        .nodes
        .iter()
        .find(|n| n.package.id == "fixture-lib 0.3.0")
        .unwrap()
        .index;
    let edge = graph
        .edges
        .iter()
        .find(|e| e.from == root_node && e.to == Some(target_node))
        .unwrap();
    assert_eq!(edge.evidence.name, "renamed");
    assert_eq!(edge.resolution, EdgeResolution::Resolved);
}

#[test]
fn cycle_terminates_and_unresolved_selector_is_explicit() {
    let report = mk_report(
        vec![
            package("", "app", &[("a", Some("a"))]),
            package("a", "a", &[("b", Some("b")), ("missing", None)]),
            package("b", "b", &[("a", Some("a"))]),
        ],
        vec![],
    );
    let graph = build_graph(
        &[GraphInput {
            lockfile: "package-lock.json",
            report: &report,
        }],
        &empty_advisories(),
    );
    assert_eq!(graph.nodes.len(), 3);
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.resolution == EdgeResolution::Missing && e.to.is_none())
    );
    assert!(graph.issues.contains(&GraphIssue::MissingDependencyTarget));
}

#[test]
fn depth_limit_is_visible() {
    let mut packages = vec![package("", "app", &[("p01", Some("p01"))])];
    for i in 1..=70 {
        let id = format!("p{i:02}");
        let next = if i < 70 {
            Some(format!("p{:02}", i + 1))
        } else {
            None
        };
        let deps: Vec<(&str, Option<&str>)> = match &next {
            Some(next) => vec![("p", Some(next.as_str()))],
            None => vec![],
        };
        packages.push(package(&id, &id, &deps));
    }
    let report = mk_report(packages, vec![]);
    let graph = build_graph(
        &[GraphInput {
            lockfile: "package-lock.json",
            report: &report,
        }],
        &affected("package-lock.json", "p70", "p70", "1.0.0"),
    );
    assert!(graph.issues.contains(&GraphIssue::DepthLimit));
    let target = graph.nodes.iter().find(|n| n.package.id == "p70").unwrap();
    assert!(target.depth_limited);
    assert!(!target.orphan);
    assert!(graph.paths.iter().all(|p| p.node != target.index));
}

#[test]
fn alternative_path_limit_is_visible() {
    let aliases: Vec<String> = (0..5).map(|i| format!("a{i}")).collect();
    let root_deps: Vec<(&str, Option<&str>)> = aliases
        .iter()
        .map(|id| (id.as_str(), Some(id.as_str())))
        .collect();
    let mut packages = vec![package("", "app", &root_deps)];
    for id in &aliases {
        packages.push(package(id, id, &[("shared", Some("shared"))]));
    }
    packages.push(package("shared", "shared", &[]));
    let report = mk_report(packages, vec![]);
    let graph = build_graph(
        &[GraphInput {
            lockfile: "package-lock.json",
            report: &report,
        }],
        &affected("package-lock.json", "shared", "shared", "1.0.0"),
    );
    assert!(graph.issues.contains(&GraphIssue::AlternativePathLimit));
    assert_eq!(graph.paths.len(), 4);
}

#[test]
fn path_limit_preserves_reachability_of_unrecorded_target() {
    let branches = ["a", "b", "c", "d"];
    let targets: Vec<_> = (0..64).map(|i| format!("target-{i:02}")).collect();
    let target_deps: Vec<_> = targets
        .iter()
        .map(|id| (id.as_str(), Some(id.as_str())))
        .collect();
    let root = package(
        "",
        "app",
        &[
            ("a", Some("a")),
            ("b", Some("b")),
            ("c", Some("c")),
            ("d", Some("d")),
            ("zz-last", Some("zz-last")),
        ],
    );
    let mut packages = vec![root, package("zz-last", "shared", &[])];
    packages.extend(branches.map(|id| package(id, id, &target_deps)));
    packages.extend(targets.iter().map(|id| package(id, "shared", &[])));
    let report = mk_report(packages, vec![]);

    let lockfile = "package-lock.json";
    let mut advisories = affected(lockfile, "zz-last", "shared", "1.0.0");
    advisories.packages[0]
        .locations
        .extend(targets.into_iter().map(|package_id| Occurrence {
            lockfile: lockfile.into(),
            package_id,
        }));
    let graph = build_graph(
        &[GraphInput {
            lockfile,
            report: &report,
        }],
        &advisories,
    );

    // The 64 earlier occurrences fill the cap with four paths each.
    let last = graph
        .nodes
        .iter()
        .find(|n| n.package.id == "zz-last")
        .unwrap();
    assert_eq!(graph.affected.len(), 65);
    assert_eq!(graph.paths.len(), 256);
    assert!(graph.paths.iter().all(|path| path.node != last.index));
    assert!(!last.orphan, "the last occurrence has a direct root edge");
    assert!(!last.depth_limited);
    assert_eq!(graph.issues, vec![GraphIssue::PathLimit]);
    assert!(!graph.complete);
}

#[test]
fn input_limit_is_visible() {
    let report = mk_report(vec![package("", "app", &[])], vec![]);
    let names: Vec<String> = (0..65).map(|i| format!("l{i}.json")).collect();
    let inputs: Vec<GraphInput> = names
        .iter()
        .map(|name| GraphInput {
            lockfile: name,
            report: &report,
        })
        .collect();
    let graph = build_graph(&inputs, &empty_advisories());
    assert!(graph.issues.contains(&GraphIssue::InputLimit));
    assert_eq!(graph.nodes.len(), 64);
}

#[test]
fn disconnected_affected_node_has_no_known_root() {
    let report = mk_report(
        vec![
            package("", "app", &[("a", Some("a"))]),
            package("a", "a", &[]),
            package("x", "x", &[]),
        ],
        vec![],
    );
    let graph = build_graph(
        &[GraphInput {
            lockfile: "package-lock.json",
            report: &report,
        }],
        &affected("package-lock.json", "x", "x", "1.0.0"),
    );
    assert!(graph.issues.contains(&GraphIssue::UnreachableAffected));
    let x = graph.nodes.iter().find(|n| n.package.id == "x").unwrap();
    assert!(x.orphan);
    assert!(graph.paths.iter().all(|p| p.node != x.index));
}

#[test]
fn ambiguous_selector_is_explicit() {
    let report = mk_report(
        vec![
            package("", "app", &[("dup", Some("dup"))]),
            package("dup", "first", &[]),
            package("dup", "second", &[]),
        ],
        vec![],
    );
    let graph = build_graph(
        &[GraphInput {
            lockfile: "package-lock.json",
            report: &report,
        }],
        &empty_advisories(),
    );
    assert!(
        graph
            .issues
            .contains(&GraphIssue::AmbiguousDependencyTarget)
    );
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.resolution == EdgeResolution::Ambiguous && e.to.is_none())
    );
}

#[test]
fn npm_workspace_link_is_explicit_and_cross_lock_targets_do_not_resolve() {
    let report = mk_report(
        vec![
            package("", "app", &[]),
            Package {
                id: "node_modules/workspace".into(),
                name: Some("workspace".into()),
                version: Some("1.0.0".into()),
                source: Source {
                    kind: SourceKind::Local,
                    reference: None,
                },
                link_target: Some("packages/workspace".into()),
                ..Package::default()
            },
            package("packages/workspace", "workspace", &[]),
        ],
        vec![],
    );
    let graph = build_graph(
        &[GraphInput {
            lockfile: "package-lock.json",
            report: &report,
        }],
        &empty_advisories(),
    );
    assert!(
        graph
            .roots
            .iter()
            .any(|r| r.evidence == RootEvidence::NpmWorkspaceLink
                && graph.nodes[r.node].package.id == "packages/workspace")
    );
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.resolution == EdgeResolution::WorkspaceLink)
    );
    let other = mk_report(vec![package("", "app", &[("same", Some("same"))])], vec![]);
    let other_target = mk_report(vec![package("same", "same", &[])], vec![]);
    let graph = build_graph(
        &[
            GraphInput {
                lockfile: "a/package-lock.json",
                report: &other,
            },
            GraphInput {
                lockfile: "b/package-lock.json",
                report: &other_target,
            },
        ],
        &empty_advisories(),
    );
    assert!(
        graph
            .edges
            .iter()
            .any(|e| e.resolution == EdgeResolution::Missing && e.to.is_none())
    );
}

#[test]
fn cargo_input_cap_and_absent_manifests_are_explicit() {
    let report = mk_cargo_report(vec![package("local", "local", &[])], vec![]);
    let labels: Vec<_> = (0..65).map(|n| format!("{n:02}/Cargo.lock")).collect();
    let inputs: Vec<_> = labels
        .iter()
        .map(|lockfile| GraphInput {
            lockfile,
            report: &report,
        })
        .collect();
    let result = build_graph(&inputs, &empty_advisories());
    assert!(result.issues.contains(&GraphIssue::InputLimit));
    assert!(result.issues.contains(&GraphIssue::MissingRoot));
    assert_eq!(result.nodes.len(), 64);
    assert!(!result.complete);
}

#[test]
fn every_workspace_link_keeps_its_edge() {
    let mut one = package("node_modules/one", "shared", &[]);
    one.link_target = Some("packages/shared".into());
    let mut two = one.clone();
    two.id = "node_modules/two".into();
    let report = mk_report(
        vec![
            package("", "root", &[]),
            one,
            two,
            package("packages/shared", "shared", &[]),
        ],
        vec![],
    );
    let graph = build_graph(
        &[GraphInput {
            lockfile: "package-lock.json",
            report: &report,
        }],
        &empty_advisories(),
    );
    let edges: Vec<_> = graph
        .edges
        .iter()
        .filter(|edge| edge.resolution == EdgeResolution::WorkspaceLink)
        .collect();
    assert_eq!(edges.len(), 2);
    assert_ne!(edges[0].from, edges[1].from);
    assert_eq!(edges[0].to, edges[1].to);
}

#[test]
fn metadata_clone_limit_rejects_large_declarations() {
    let manifest = ManifestContext {
        name: Some("local".into()),
        version: Some("1.0.0".into()),
        dependencies: vec![Dependency {
            name: "x".repeat(8 * 1024 * 1024 + 1),
            ..Dependency::default()
        }],
        ..ManifestContext::default()
    };
    let report = mk_cargo_report(vec![package("local", "local", &[])], vec![manifest]);
    let graph = build_graph(
        &[GraphInput {
            lockfile: "Cargo.lock",
            report: &report,
        }],
        &empty_advisories(),
    );
    assert!(graph.issues.contains(&GraphIssue::CloneByteLimit));
    assert!(graph.nodes.is_empty());
}

#[test]
fn equivalent_lockfile_order_is_deterministic() {
    let a = mk_report(vec![package("", "a", &[])], vec![]);
    let b = mk_report(vec![package("", "b", &[])], vec![]);
    let input = [
        GraphInput {
            lockfile: "a",
            report: &a,
        },
        GraphInput {
            lockfile: "b",
            report: &b,
        },
    ];
    assert_eq!(
        build_graph(&input, &empty_advisories()),
        build_graph(&[input[1], input[0]], &empty_advisories())
    );
}

#[test]
fn work_exhaustion_keeps_reachability_unknown() {
    let mut nodes = vec![package("hub", "hub", &[])];
    nodes[0].dependencies = (0..16_000)
        .map(|n| Dependency {
            name: format!("leaf-{n}"),
            target: Some(format!("leaf-{n}")),
            ..Dependency::default()
        })
        .collect();
    for n in 0..16_000 {
        nodes.push(package(&format!("leaf-{n}"), &format!("leaf-{n}"), &[]));
    }
    let manifests: Vec<_> = (0..64)
        .map(|n| ManifestContext {
            path: format!("root-{n}/Cargo.toml"),
            name: Some(format!("root-{n}")),
            version: Some("1.0.0".into()),
            ..ManifestContext::default()
        })
        .collect();
    for n in 0..64 {
        nodes.push(package(
            &format!("root-{n}"),
            &format!("root-{n}"),
            &[("hub", Some("hub"))],
        ));
    }
    let report = mk_cargo_report(nodes, manifests);
    let graph = build_graph(
        &[GraphInput {
            lockfile: "Cargo.lock",
            report: &report,
        }],
        &empty_advisories(),
    );
    assert!(graph.issues.contains(&GraphIssue::WorkLimit));
    assert!(!graph.complete);
}

#[test]
fn alias_processing_has_an_explicit_work_budget() {
    let manifest = ManifestContext {
        path: "Cargo.toml".into(),
        name: Some("local".into()),
        version: Some("1.0.0".into()),
        dependencies: vec![
            Dependency {
                name: "x".into(),
                ..Dependency::default()
            };
            100_001
        ],
        ..ManifestContext::default()
    };
    let report = mk_cargo_report(vec![package("local", "local", &[])], vec![manifest]);
    let graph = build_graph(
        &[GraphInput {
            lockfile: "Cargo.lock",
            report: &report,
        }],
        &empty_advisories(),
    );
    assert!(graph.issues.contains(&GraphIssue::WorkLimit));
    assert!(!graph.complete);
}
