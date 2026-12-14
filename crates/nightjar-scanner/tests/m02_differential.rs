//! Explicit opt-in comparison against precomputed metadata and pinned lockfile bytes.
use std::{collections::BTreeSet, fs, path::PathBuf};

use nightjar_scanner::{Ecosystem, ManifestInput, ParseStatus, SourceKind, parse_lockfile};
use serde_json::Value;

fn corpus() -> PathBuf {
    std::env::var_os("NIGHTJAR_M02_CORPUS")
        .expect("set NIGHTJAR_M02_CORPUS to the external evidence layout")
        .into()
}

#[test]
#[ignore = "uses separately prepared offline Cargo/npm reference metadata"]
fn controlled_metadata_agrees() {
    let cargo = corpus().join("cargo");
    let lock = fs::read(cargo.join("Cargo.lock")).unwrap();
    let manifest = fs::read(cargo.join("Cargo.toml")).unwrap();
    let member = fs::read(cargo.join("crates/local/Cargo.toml")).unwrap();
    let result = parse_lockfile(
        Ecosystem::Cargo,
        &lock,
        &[
            ManifestInput {
                path: "Cargo.toml",
                bytes: &manifest,
            },
            ManifestInput {
                path: "crates/local/Cargo.toml",
                bytes: &member,
            },
        ],
    );
    let reference: Value =
        serde_json::from_slice(&fs::read(cargo.join("metadata.json")).unwrap()).unwrap();
    let actual: BTreeSet<_> = result
        .packages
        .iter()
        .map(|pkg| {
            (
                pkg.name.as_deref().unwrap(),
                pkg.version.as_deref().unwrap(),
            )
        })
        .collect();
    let expected: BTreeSet<_> = reference["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pkg| {
            (
                pkg["name"].as_str().unwrap(),
                pkg["version"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(actual, expected);
    assert_eq!(result.status, ParseStatus::Valid);
    let app = result
        .packages
        .iter()
        .find(|pkg| pkg.name.as_deref() == Some("fixture-app"))
        .unwrap();
    let target = result
        .packages
        .iter()
        .find(|pkg| Some(pkg.id.as_str()) == app.dependencies[0].target.as_deref())
        .unwrap();
    let ref_source = reference["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pkg| pkg["name"] == "fixture-app")
        .unwrap();
    let ref_target = reference["resolve"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|node| node["id"] == ref_source["id"])
        .unwrap()["deps"]
        .as_array()
        .unwrap()
        .first()
        .unwrap();
    assert_eq!(ref_target["name"], "renamed");
    assert_eq!(target.name.as_deref(), Some("fixture-lib"));
    assert!(
        ref_target["pkg"]
            .as_str()
            .unwrap()
            .contains("#fixture-lib@")
    );
    assert!(
        result.manifests[0]
            .dependencies
            .iter()
            .any(|dep| dep.name == "renamed" && dep.package.as_deref() == target.name.as_deref())
    );

    let npm = corpus().join("npm");
    let lock = fs::read(npm.join("package-lock.json")).unwrap();
    let result = parse_lockfile(Ecosystem::Npm, &lock, &[]);
    let reference: Value =
        serde_json::from_slice(&fs::read(npm.join("metadata.json")).unwrap()).unwrap();
    let reference = reference.as_array().unwrap();
    assert_eq!(result.status, ParseStatus::Valid);
    assert_eq!(result.packages.len(), reference.len());
    for package in &result.packages {
        let expected = reference
            .iter()
            .find(|entry| entry["path"].as_str() == Some(&package.id))
            .unwrap();
        assert_eq!(package.name.as_deref(), expected["name"].as_str());
        assert_eq!(package.version.as_deref(), expected["version"].as_str());
        assert_eq!(package.link_target.as_deref(), expected["target"].as_str());
        let actual: BTreeSet<_> = package
            .dependencies
            .iter()
            .map(|dep| (dep.name.as_str(), dep.target.as_deref()))
            .collect();
        let expected: BTreeSet<_> = expected["edges"]
            .as_array()
            .unwrap()
            .iter()
            .map(|edge| (edge[0].as_str().unwrap(), edge[1].as_str()))
            .collect();
        assert_eq!(actual, expected, "npm occurrence {}", package.id);
    }
}

#[test]
#[ignore = "uses separately downloaded and hash-verified public lockfile bytes"]
fn pinned_public_inventory_agrees_with_raw_records() {
    let root = corpus();
    let lock = fs::read(root.join("ripgrep.lock")).unwrap();
    let cargo = parse_lockfile(Ecosystem::Cargo, &lock, &[]);
    assert_eq!(cargo.status, ParseStatus::Valid, "{:?}", cargo.issues);
    assert_eq!(cargo.packages.len(), 64);
    assert_eq!(
        cargo
            .packages
            .iter()
            .filter(|pkg| pkg.source.kind == SourceKind::CratesIo)
            .count(),
        54
    );

    let lock = fs::read(root.join("npm-public.json")).unwrap();
    let npm = parse_lockfile(Ecosystem::Npm, &lock, &[]);
    assert_eq!(npm.version, Some(3));
    assert_eq!(npm.packages.len(), 1_202);
    assert_eq!(
        npm.packages
            .iter()
            .filter(|pkg| pkg.link_target.is_some())
            .count(),
        16
    );
    println!(
        "reference inventories: Cargo {} {:?}; npm {} {:?}, {} recorded issues and {} omitted",
        cargo.packages.len(),
        cargo.status,
        npm.packages.len(),
        npm.status,
        npm.issues.len(),
        npm.omitted_issues
    );
    if let Some(issue) = npm.issues.first() {
        println!("first npm limitation: {issue:?}");
    }
}
