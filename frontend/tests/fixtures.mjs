export const sha = "a".repeat(40);
export const repo = "https://github.com/example/project";
export const report = {
  schema_version: 1,
  scanner_version: "0.1.0",
  status: "partial",
  ingestion: {
    repository: repo,
    commit: sha,
    tree: "b".repeat(40),
    status: "complete",
    files: [],
    issues: [],
    omitted_issues: 0,
  },
  lockfiles: [],
  intelligence: {
    status: "available",
    snapshot: "live-unversioned",
    snapshot_provenance: "service_supplied",
    evidence_sha256: "c".repeat(64),
    result: { provider: "fixture", packages: [], input_incomplete: true },
  },
  graph: { nodes: [], edges: [], roots: [], affected: [], paths: [], issues: [], complete: false },
  heuristics: "not_evaluated",
  severity: "unknown",
  confidence: "unknown",
  runtime_reachability: "unknown",
};
