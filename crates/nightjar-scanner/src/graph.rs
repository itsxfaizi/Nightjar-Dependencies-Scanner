//! Deterministic, bounded dependency relationships over parsed lockfiles.
//!
//! Native indexed adjacency is used instead of Petgraph: Nightjar needs only bounded
//! BFS, while retaining unresolved parser evidence and explicit resource cutoffs.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::Serialize;

use crate::advisory::AdvisoryReport;
use crate::{Dependency, Ecosystem, Package, ParseReport, SourceKind};

const MAX_NODES: usize = 25_000;
const MAX_EDGES: usize = 100_000;
const MAX_DEPTH: usize = 64;
const MAX_ALTERNATIVES: usize = 4;
const MAX_PATHS: usize = 256;
const MAX_WORK: usize = 1_000_000;
const MAX_CLONE_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROOTS: usize = 64;
const MAX_TARGETS: usize = 128;

#[derive(Clone, Copy)]
pub struct GraphInput<'a> {
    pub lockfile: &'a str,
    pub report: &'a ParseReport,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GraphReport {
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub roots: Vec<GraphRoot>,
    pub affected: Vec<AffectedOccurrence>,
    pub paths: Vec<AffectedPath>,
    pub issues: Vec<GraphIssue>,
    pub complete: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GraphNode {
    pub index: usize,
    pub lockfile: String,
    pub package: Package,
    pub orphan: bool,
    /// True when an affected node is only reachable beyond `MAX_DEPTH`; `orphan`
    /// is reserved for affected nodes with no root path at all.
    pub depth_limited: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GraphEdge {
    pub from: usize,
    pub to: Option<usize>,
    pub evidence: Dependency,
    pub resolution: EdgeResolution,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EdgeResolution {
    Resolved,
    Missing,
    Ambiguous,
    WorkspaceLink,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct GraphRoot {
    pub node: usize,
    pub evidence: RootEvidence,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RootEvidence {
    NpmLockfileRoot,
    NpmWorkspaceLink,
    CargoManifest,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AffectedOccurrence {
    pub node: usize,
    pub advisory_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AffectedPath {
    pub node: usize,
    pub root: usize,
    pub nodes: Vec<usize>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum GraphIssue {
    NodeLimit,
    EdgeLimit,
    CloneByteLimit,
    RootLimit,
    TargetLimit,
    WorkLimit,
    DepthLimit,
    PathLimit,
    MissingRoot,
    AmbiguousRoot,
    MissingLinkTarget,
    AmbiguousLinkTarget,
    MissingDependencyTarget,
    AmbiguousDependencyTarget,
    FindingLocationMismatch,
    UnreachableAffected,
    AlternativePathLimit,
    InputIncomplete,
    InputLimit,
}

/// Construct a lockfile-local graph. Resolution uses parser target IDs only; it never
/// guesses by package name or creates edges from zero-indegree nodes.
pub fn build_graph(inputs: &[GraphInput<'_>], advisories: &AdvisoryReport) -> GraphReport {
    let mut out = GraphReport {
        nodes: vec![],
        edges: vec![],
        roots: vec![],
        affected: vec![],
        paths: vec![],
        issues: vec![],
        complete: true,
    };
    let mut issue_set = BTreeSet::new();
    if advisories.input_incomplete {
        issue(&mut issue_set, GraphIssue::InputIncomplete);
    }
    if inputs.len() > 64 {
        issue(&mut issue_set, GraphIssue::InputLimit);
    }
    let mut clone_bytes = 0usize;
    let mut by_lock = BTreeMap::<String, BTreeMap<String, usize>>::new();
    let mut source_meta = BTreeMap::<String, (Ecosystem, Vec<crate::ManifestContext>)>::new();
    let mut package_deps: Vec<(usize, Vec<Dependency>)> = Vec::new();
    let mut packages_by_key = BTreeMap::<(String, String), Vec<usize>>::new();
    let mut inputs_sorted: Vec<_> = inputs.iter().collect();
    inputs_sorted.sort_by_key(|i| i.lockfile);
    for input in inputs_sorted.iter().copied().take(64) {
        let manifest_bytes: usize = input
            .report
            .manifests
            .iter()
            .map(|m| {
                m.dependencies.iter().map(dependency_bytes).sum::<usize>()
                    + m.path.len()
                    + m.name.as_ref().map_or(0, String::len)
                    + m.version.as_ref().map_or(0, String::len)
                    + m.workspace_path.as_ref().map_or(0, String::len)
                    + m.workspace.as_ref().map_or(0, |w| {
                        w.members.iter().map(String::len).sum::<usize>()
                            + w.exclude.iter().map(String::len).sum::<usize>()
                            + w.default_members.iter().map(String::len).sum::<usize>()
                            + w.package_version.as_ref().map_or(0, String::len)
                    })
            })
            .sum();
        clone_bytes = clone_bytes
            .saturating_add(input.lockfile.len())
            .saturating_add(manifest_bytes);
        if clone_bytes > MAX_CLONE_BYTES {
            issue(&mut issue_set, GraphIssue::CloneByteLimit);
            break;
        }
        source_meta.insert(
            input.lockfile.to_owned(),
            (input.report.ecosystem, input.report.manifests.clone()),
        );
        if input.report.status != crate::ParseStatus::Valid {
            issue(&mut issue_set, GraphIssue::InputIncomplete);
        }
        let mut packages: Vec<_> = input.report.packages.iter().collect();
        packages.sort_by(|a, b| a.id.cmp(&b.id));
        for p in packages {
            if out.nodes.len() >= MAX_NODES {
                issue(&mut issue_set, GraphIssue::NodeLimit);
                break;
            }
            let bytes = package_bytes(p).saturating_add(input.lockfile.len());
            clone_bytes = clone_bytes.saturating_add(bytes);
            if clone_bytes > MAX_CLONE_BYTES {
                issue(&mut issue_set, GraphIssue::CloneByteLimit);
                break;
            }
            let index = out.nodes.len();
            out.nodes.push(GraphNode {
                index,
                lockfile: input.lockfile.to_owned(),
                package: p.clone(),
                orphan: false,
                depth_limited: false,
            });
            by_lock
                .entry(input.lockfile.to_owned())
                .or_default()
                .entry(p.id.clone())
                .and_modify(|v| *v = usize::MAX)
                .or_insert(index);
            packages_by_key
                .entry((input.lockfile.to_owned(), p.id.clone()))
                .or_default()
                .push(index);
            package_deps.push((index, p.dependencies.clone()));
        }
    }
    let aliases = build_cargo_aliases(&inputs_sorted, &out, &source_meta, &mut issue_set);
    let mut edge_specs = Vec::new();
    'edges: for (from, deps) in package_deps {
        for dependency in &deps {
            if edge_specs.len() >= MAX_EDGES {
                issue(&mut issue_set, GraphIssue::EdgeLimit);
                break 'edges;
            }
            let evidence = annotate_dependency(from, dependency, &out, &by_lock, &aliases);
            edge_specs.push((from, evidence, dependency.target.clone()));
        }
    }
    for (from, evidence, target) in edge_specs {
        let lock = &out.nodes[from].lockfile;
        let (to, resolution) = match target
            .as_deref()
            .and_then(|t| by_lock.get(lock).and_then(|m| m.get(t)).copied())
        {
            Some(usize::MAX) => {
                issue(&mut issue_set, GraphIssue::AmbiguousDependencyTarget);
                (None, EdgeResolution::Ambiguous)
            }
            Some(index) => (Some(index), EdgeResolution::Resolved),
            None => {
                issue(&mut issue_set, GraphIssue::MissingDependencyTarget);
                (None, EdgeResolution::Missing)
            }
        };
        out.edges.push(GraphEdge {
            from,
            to,
            evidence,
            resolution,
        });
    }
    // npm roots are explicit empty-ID entries; link destinations are workspace roots.
    for (lock, ids) in &by_lock {
        if let Some(index) = ids.get("").copied().filter(|i| *i != usize::MAX) {
            out.roots.push(GraphRoot {
                node: index,
                evidence: RootEvidence::NpmLockfileRoot,
            });
        }
        let mut links: BTreeSet<(usize, String)> = BTreeSet::new();
        for node in out.nodes.iter().filter(|n| &n.lockfile == lock) {
            if let Some(target) = &node.package.link_target {
                links.insert((node.index, target.clone()));
            }
        }
        for (link_index, target) in links {
            match ids.get(&target).copied() {
                Some(i) if i != usize::MAX => {
                    out.roots.push(GraphRoot {
                        node: i,
                        evidence: RootEvidence::NpmWorkspaceLink,
                    });
                    if out.edges.len() < MAX_EDGES {
                        out.edges.push(GraphEdge {
                            from: link_index,
                            to: Some(i),
                            evidence: Dependency {
                                name: out.nodes[i].package.name.clone().unwrap_or_default(),
                                package: Some(target.clone()),
                                kind: crate::DependencyKind::Workspace,
                                target: Some(target.clone()),
                                ..Dependency::default()
                            },
                            resolution: EdgeResolution::WorkspaceLink,
                        });
                    } else {
                        issue(&mut issue_set, GraphIssue::EdgeLimit);
                    }
                }
                Some(_) => issue(&mut issue_set, GraphIssue::AmbiguousLinkTarget),
                None => issue(&mut issue_set, GraphIssue::MissingLinkTarget),
            }
        }
    }
    // Cargo roots require a unique manifest coordinate match to a local lock record.
    for (lockfile, (ecosystem, manifests)) in &source_meta {
        if *ecosystem != Ecosystem::Cargo {
            continue;
        }
        if !manifests.iter().any(|manifest| manifest.name.is_some()) {
            issue(&mut issue_set, GraphIssue::MissingRoot);
        }
        let defaults: BTreeSet<_> = manifests
            .iter()
            .filter_map(|m| m.workspace.as_ref()?.package_version.clone())
            .collect();
        for manifest in manifests {
            let Some(name) = manifest.name.as_deref() else {
                if manifest.workspace.is_none() {
                    issue(&mut issue_set, GraphIssue::MissingRoot);
                }
                continue;
            };
            let version = if manifest.version_inherited {
                manifest.version.as_deref().or_else(|| {
                    if defaults.len() == 1 {
                        defaults.iter().next().map(String::as_str)
                    } else {
                        None
                    }
                })
            } else {
                manifest.version.as_deref()
            };
            let Some(version) = version else {
                issue(&mut issue_set, GraphIssue::MissingRoot);
                continue;
            };
            let matches: Vec<_> = out
                .nodes
                .iter()
                .filter(|n| {
                    &n.lockfile == lockfile
                        && n.package.name.as_deref() == Some(name)
                        && n.package.version.as_deref() == Some(version)
                        && n.package.source.kind == SourceKind::Local
                })
                .map(|n| n.index)
                .collect();
            match matches.as_slice() {
                [node] => out.roots.push(GraphRoot {
                    node: *node,
                    evidence: RootEvidence::CargoManifest,
                }),
                [] => issue(&mut issue_set, GraphIssue::MissingRoot),
                _ => issue(&mut issue_set, GraphIssue::AmbiguousRoot),
            }
        }
    }
    out.roots.sort_by_key(|r| (r.node, r.evidence as u8));
    out.roots.dedup();
    if out.roots.len() > MAX_ROOTS {
        out.roots.truncate(MAX_ROOTS);
        issue(&mut issue_set, GraphIssue::RootLimit);
    }
    out.edges
        .sort_by_key(|e| (e.from, e.to, e.evidence.clone()));
    let mut adjacency = vec![Vec::<usize>::new(); out.nodes.len()];
    for e in &out.edges {
        if let Some(to) = e.to {
            adjacency[e.from].push(to);
        }
    }
    for a in &mut adjacency {
        a.sort_unstable();
        a.dedup();
    }
    let mut reverse_adjacency = vec![Vec::<usize>::new(); out.nodes.len()];
    for e in &out.edges {
        if let Some(to) = e.to {
            reverse_adjacency[to].push(e.from);
        }
    }
    for a in &mut reverse_adjacency {
        a.sort_unstable();
        a.dedup();
    }
    let mut cutoff_nodes = BTreeSet::new();
    let mut target_map = BTreeMap::<usize, BTreeSet<String>>::new();
    let mut finding_work = 0usize;
    'coverage: for coverage in &advisories.packages {
        let Some(q) = coverage.query.as_ref() else {
            continue;
        };
        for finding in &coverage.findings {
            for occ in &coverage.locations {
                finding_work += 1;
                if finding_work > MAX_WORK {
                    issue(&mut issue_set, GraphIssue::WorkLimit);
                    break 'coverage;
                }
                let Some(candidates) =
                    packages_by_key.get(&(occ.lockfile.clone(), occ.package_id.clone()))
                else {
                    issue(&mut issue_set, GraphIssue::FindingLocationMismatch);
                    continue;
                };
                for &node in candidates {
                    let p = &out.nodes[node].package;
                    let ecosystem = inputs
                        .iter()
                        .find(|i| i.lockfile == occ.lockfile)
                        .map(|i| i.report.ecosystem);
                    if p.name.as_deref() == Some(q.name())
                        && p.version.as_deref() == Some(q.version())
                        && ecosystem == Some(q.ecosystem())
                    {
                        target_map
                            .entry(node)
                            .or_default()
                            .insert(finding.id.clone());
                    } else {
                        issue(&mut issue_set, GraphIssue::FindingLocationMismatch);
                    }
                }
            }
        }
    }
    if target_map.len() > MAX_TARGETS {
        target_map = target_map.into_iter().take(MAX_TARGETS).collect();
        issue(&mut issue_set, GraphIssue::TargetLimit);
    }
    for (node, ids) in &target_map {
        out.affected.push(AffectedOccurrence {
            node: *node,
            advisory_ids: ids.iter().cloned().collect(),
        });
    }
    let mut work = 0usize;
    let mut reachable_targets = BTreeSet::new();
    let roots = out.roots.clone();
    for root in roots.iter().take(MAX_ROOTS) {
        let mut dist = vec![usize::MAX; out.nodes.len()];
        let mut q = VecDeque::new();
        dist[root.node] = 0;
        q.push_back(root.node);
        while let Some(n) = q.pop_front() {
            work += 1;
            if work > MAX_WORK {
                issue(&mut issue_set, GraphIssue::WorkLimit);
                break;
            }
            if dist[n] >= MAX_DEPTH {
                if !adjacency[n].is_empty() {
                    issue(&mut issue_set, GraphIssue::DepthLimit);
                    cutoff_nodes.insert(n);
                }
                continue;
            }
            for &to in &adjacency[n] {
                if dist[to] == usize::MAX {
                    dist[to] = dist[n] + 1;
                    q.push_back(to);
                }
            }
        }
        let targets: Vec<_> = target_map
            .keys()
            .copied()
            .filter(|&t| out.nodes[t].lockfile == out.nodes[root.node].lockfile)
            .collect();
        for target in targets {
            if dist[target] == usize::MAX {
                continue;
            }
            reachable_targets.insert(target);
            let mut reverse_paths = vec![vec![target]];
            while reverse_paths
                .first()
                .is_some_and(|p| *p.last().unwrap() != root.node)
            {
                let mut next = Vec::new();
                for path in reverse_paths {
                    let last = *path.last().unwrap();
                    for &predecessor in &reverse_adjacency[last] {
                        work += 1;
                        if work > MAX_WORK {
                            issue(&mut issue_set, GraphIssue::WorkLimit);
                            break;
                        }
                        if dist[predecessor].checked_add(1) == Some(dist[last]) {
                            let mut p = path.clone();
                            p.push(predecessor);
                            next.push(p);
                        }
                    }
                    if next.len() > MAX_ALTERNATIVES {
                        issue(&mut issue_set, GraphIssue::AlternativePathLimit);
                        next.truncate(MAX_ALTERNATIVES);
                    }
                    if work > MAX_WORK {
                        break;
                    }
                }
                reverse_paths = next;
                if reverse_paths.is_empty() || work > MAX_WORK {
                    break;
                }
            }
            for mut nodes in reverse_paths
                .into_iter()
                .filter(|p| p.last() == Some(&root.node))
            {
                nodes.reverse();
                if out.paths.len() >= MAX_PATHS {
                    issue(&mut issue_set, GraphIssue::PathLimit);
                    break;
                }
                out.paths.push(AffectedPath {
                    node: target,
                    root: root.node,
                    nodes,
                });
            }
        }
    }
    let mut cutoff_seen = vec![false; out.nodes.len()];
    let mut cutoff_queue = VecDeque::new();
    for &node in &cutoff_nodes {
        if !cutoff_seen[node] {
            cutoff_seen[node] = true;
            cutoff_queue.push_back(node);
        }
    }
    while let Some(node) = cutoff_queue.pop_front() {
        work += 1;
        if work > MAX_WORK {
            issue(&mut issue_set, GraphIssue::WorkLimit);
            break;
        }
        for &to in &adjacency[node] {
            if !cutoff_seen[to] {
                cutoff_seen[to] = true;
                cutoff_queue.push_back(to);
            }
        }
    }
    for affected in &out.affected {
        if reachable_targets.contains(&affected.node) {
            continue;
        }
        if work > MAX_WORK || issue_set.contains(&GraphIssue::RootLimit) {
            continue;
        }
        if cutoff_seen[affected.node] {
            out.nodes[affected.node].depth_limited = true;
        } else {
            out.nodes[affected.node].orphan = true;
            issue(&mut issue_set, GraphIssue::UnreachableAffected);
        }
    }
    out.paths
        .sort_by(|a, b| (a.node, a.root, &a.nodes).cmp(&(b.node, b.root, &b.nodes)));
    out.issues = issue_set.into_iter().collect();
    out.complete = out.issues.is_empty();
    out
}

fn issue(set: &mut BTreeSet<GraphIssue>, value: GraphIssue) {
    set.insert(value);
}

fn package_bytes(p: &Package) -> usize {
    let mut n = p.id.len()
        + p.name.as_ref().map_or(0, String::len)
        + p.version.as_ref().map_or(0, String::len)
        + p.purl.as_ref().map_or(0, String::len)
        + p.integrity.as_ref().map_or(0, String::len)
        + p.install_name.as_ref().map_or(0, String::len)
        + p.link_target.as_ref().map_or(0, String::len)
        + p.source.reference.as_ref().map_or(0, String::len);
    for d in &p.dependencies {
        n = n.saturating_add(
            d.name.len()
                + d.package.as_ref().map_or(0, String::len)
                + d.requirement.as_ref().map_or(0, String::len)
                + d.condition.as_ref().map_or(0, String::len)
                + d.target.as_ref().map_or(0, String::len)
                + d.source.as_ref().map_or(0, String::len),
        );
    }
    n
}

fn build_cargo_aliases(
    inputs: &[&GraphInput<'_>],
    out: &GraphReport,
    source_meta: &BTreeMap<String, (Ecosystem, Vec<crate::ManifestContext>)>,
    issues: &mut BTreeSet<GraphIssue>,
) -> BTreeMap<(usize, usize), String> {
    let mut coordinates = BTreeMap::<(&str, &str, &str), Option<usize>>::new();
    for node in &out.nodes {
        if node.package.source.kind != SourceKind::Local {
            continue;
        }
        if let (Some(name), Some(version)) = (&node.package.name, &node.package.version) {
            coordinates
                .entry((&node.lockfile, name, version))
                .and_modify(|value| *value = None)
                .or_insert(Some(node.index));
        }
    }
    let mut work = 0usize;
    let mut aliases = BTreeMap::new();
    for input in inputs {
        if input.report.ecosystem != Ecosystem::Cargo {
            continue;
        }
        let Some((_, manifests)) = source_meta.get(input.lockfile) else {
            continue;
        };
        let defaults: BTreeSet<String> = manifests
            .iter()
            .filter_map(|m| m.workspace.as_ref()?.package_version.clone())
            .collect();
        let default_version = if defaults.len() == 1 {
            defaults.iter().next().cloned()
        } else {
            None
        };
        let effective_version = |manifest: &crate::ManifestContext| -> Option<String> {
            if let Some(version) = &manifest.version {
                return Some(version.clone());
            }
            if manifest.version_inherited {
                default_version.clone()
            } else {
                None
            }
        };
        let mut manifests_by_dir = BTreeMap::<String, (String, String)>::new();
        for manifest in manifests {
            let Some(name) = manifest.name.as_deref() else {
                continue;
            };
            let Some(version) = effective_version(manifest) else {
                continue;
            };
            let dir = manifest_dir(&manifest.path).to_owned();
            match manifests_by_dir.entry(dir) {
                std::collections::btree_map::Entry::Occupied(mut entry) => {
                    entry.insert((String::new(), String::new()));
                }
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert((name.to_owned(), version));
                }
            }
        }
        for manifest in manifests {
            let Some(name) = manifest.name.as_deref() else {
                continue;
            };
            let Some(version) = effective_version(manifest) else {
                continue;
            };
            let Some(dependent) = coordinates
                .get(&(input.lockfile, name, version.as_str()))
                .copied()
                .flatten()
            else {
                continue;
            };
            for dependency in &manifest.dependencies {
                work += 1;
                if work > MAX_EDGES {
                    issue(issues, GraphIssue::WorkLimit);
                    return aliases;
                }
                let Some(target_name) = dependency.package.as_deref() else {
                    continue;
                };
                if dependency.name == target_name {
                    continue;
                }
                let Some(source) = dependency.source.as_deref() else {
                    continue;
                };
                let Some(target_dir) = source
                    .strip_prefix("path:")
                    .map(|path| path.trim_end_matches('/'))
                else {
                    continue;
                };
                let Some((target_name_manifest, target_version)) = manifests_by_dir.get(target_dir)
                else {
                    continue;
                };
                if target_name_manifest.is_empty() || target_name_manifest != target_name {
                    continue;
                }
                let Some(target) = coordinates
                    .get(&(input.lockfile, target_name, target_version.as_str()))
                    .copied()
                    .flatten()
                else {
                    continue;
                };
                match aliases.get(&(dependent, target)) {
                    Some(existing) if existing == &dependency.name => {}
                    Some(_) => {
                        aliases.remove(&(dependent, target));
                    }
                    None => {
                        aliases.insert((dependent, target), dependency.name.clone());
                    }
                }
            }
        }
    }
    aliases
}

fn manifest_dir(path: &str) -> &str {
    let path = path.trim_start_matches("./");
    match path.rfind('/') {
        Some(pos) if pos > 0 => &path[..pos],
        _ => "",
    }
}

fn annotate_dependency(
    from: usize,
    dependency: &Dependency,
    out: &GraphReport,
    by_lock: &BTreeMap<String, BTreeMap<String, usize>>,
    aliases: &BTreeMap<(usize, usize), String>,
) -> Dependency {
    let Some(target_id) = dependency.target.as_deref() else {
        return dependency.clone();
    };
    let lock = &out.nodes[from].lockfile;
    let Some(to) = by_lock
        .get(lock)
        .and_then(|manifests| manifests.get(target_id))
        .copied()
    else {
        return dependency.clone();
    };
    if to == usize::MAX {
        return dependency.clone();
    }
    let Some(alias) = aliases.get(&(from, to)) else {
        return dependency.clone();
    };
    let mut annotated = dependency.clone();
    annotated.name = alias.clone();
    annotated
}

fn dependency_bytes(d: &Dependency) -> usize {
    d.name.len()
        + d.package.as_ref().map_or(0, String::len)
        + d.requirement.as_ref().map_or(0, String::len)
        + d.condition.as_ref().map_or(0, String::len)
        + d.target.as_ref().map_or(0, String::len)
        + d.source.as_ref().map_or(0, String::len)
}
