//! Compare graph relationships with separately prepared, trusted metadata.
use nightjar_scanner::advisory::AdvisoryReport;
use nightjar_scanner::graph::{GraphInput, build_graph};
use nightjar_scanner::{Ecosystem, ManifestInput, parse_lockfile};
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::PathBuf};

#[test]
#[ignore = "requires the controlled M02 Cargo/npm metadata corpus"]
fn controlled_graph_edges_agree() {
    let corpus = PathBuf::from(std::env::var_os("NIGHTJAR_M02_CORPUS").unwrap());
    let advisory = AdvisoryReport {
        provider: "fixture",
        packages: vec![],
        input_incomplete: false,
    };
    let cargo = corpus.join("cargo");
    let lock = fs::read(cargo.join("Cargo.lock")).unwrap();
    let root = fs::read(cargo.join("Cargo.toml")).unwrap();
    let member = fs::read(cargo.join("crates/local/Cargo.toml")).unwrap();
    let parsed = parse_lockfile(
        Ecosystem::Cargo,
        &lock,
        &[
            ManifestInput {
                path: "Cargo.toml",
                bytes: &root,
            },
            ManifestInput {
                path: "crates/local/Cargo.toml",
                bytes: &member,
            },
        ],
    );
    let graph = build_graph(
        &[GraphInput {
            lockfile: "Cargo.lock",
            report: &parsed,
        }],
        &advisory,
    );
    let metadata: Value =
        serde_json::from_slice(&fs::read(cargo.join("metadata.json")).unwrap()).unwrap();
    assert_eq!(
        graph.nodes.len(),
        metadata["packages"].as_array().unwrap().len()
    );
    assert_eq!(
        graph.roots.len(),
        metadata["workspace_members"].as_array().unwrap().len()
    );
    let names = |id: &str| {
        metadata["packages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap()["name"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let expected: BTreeSet<(String, String, String)> = metadata["resolve"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|n| {
            n["deps"].as_array().unwrap().iter().map(|dep| {
                (
                    names(n["id"].as_str().unwrap()),
                    dep["name"].as_str().unwrap().to_owned(),
                    names(dep["pkg"].as_str().unwrap()),
                )
            })
        })
        .collect();
    let actual: BTreeSet<(String, String, String)> = graph
        .edges
        .iter()
        .filter_map(|e| {
            e.to.map(|to| {
                (
                    graph.nodes[e.from].package.name.clone().unwrap(),
                    e.evidence.name.clone(),
                    graph.nodes[to].package.name.clone().unwrap(),
                )
            })
        })
        .collect();
    assert_eq!(actual, expected);

    let npm = corpus.join("npm");
    let parsed = parse_lockfile(
        Ecosystem::Npm,
        &fs::read(npm.join("package-lock.json")).unwrap(),
        &[],
    );
    let graph = build_graph(
        &[GraphInput {
            lockfile: "package-lock.json",
            report: &parsed,
        }],
        &advisory,
    );
    let metadata: Value =
        serde_json::from_slice(&fs::read(npm.join("metadata.json")).unwrap()).unwrap();
    assert_eq!(graph.nodes.len(), metadata.as_array().unwrap().len());
    let expected: BTreeSet<_> = metadata
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|n| {
            n["edges"].as_array().unwrap().iter().map(|edge| {
                (
                    n["path"].as_str().unwrap().to_owned(),
                    edge[0].as_str().unwrap().to_owned(),
                    edge[1].as_str().map(str::to_owned),
                )
            })
        })
        .collect();
    let actual: BTreeSet<_> = graph
        .edges
        .iter()
        .filter(|e| e.resolution != nightjar_scanner::graph::EdgeResolution::WorkspaceLink)
        .map(|e| {
            (
                graph.nodes[e.from].package.id.clone(),
                e.evidence.name.clone(),
                e.to.map(|to| graph.nodes[to].package.id.clone()),
            )
        })
        .collect();
    assert_eq!(actual, expected);
}
