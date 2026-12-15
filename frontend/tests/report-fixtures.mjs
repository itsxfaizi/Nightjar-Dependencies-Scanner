import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";

// Replay the original checked-in UI fixture as data.
const legacy = readFileSync(new URL("../../tests/ui/coverage-regression.html", import.meta.url), "utf8");
const start = legacy.indexOf("const report = ");
const end = legacy.indexOf("const failures = []", start);
assert.ok(start >= 0 && end > start);
const original = runInNewContext(legacy.slice(start, end) + "report");
export const baselineReport = structuredClone(original);

export function mixedReport() {
  const report = structuredClone(baselineReport);
  const first = report.intelligence.result.packages[1];
  const id = first.findings[0].id;
  first.locations.push({ lockfile: "Cargo.lock", package_id: "serde-second" });
  first.findings[0].records[0].affected_by = [
    { kind: "range", range_type: "SEMVER", introduced: "0", boundary: { kind: "fixed", version: "1.0.1" }, limit: null },
  ];
  const malware = {
    status: "queried", query: { ecosystem: "npm", name: "danger-fixture", version: "4.0.0" },
    package: null, skip_reason: null, problems: [], withdrawn: [],
    locations: [{ lockfile: "package-lock.json", package_id: "node_modules/danger-fixture" }],
    findings: [{
      category: "published_malware", id: "MAL-FIXTURE-1", aliases: ["ALIAS-MAL-1"], fixed_versions: [],
      records: [{ id: "MAL-FIXTURE-1", modified: "2025-01-01T00:00:00Z", published: "2024-12-25T00:00:00Z",
        aliases: ["ALIAS-MAL-1"], sha256: "d".repeat(64), affected_by: [{ kind: "listed_version", version: "4.0.0" }] }],
    }],
  };
  report.intelligence.result.packages.push(malware);
  // Deliberately supply the same advisory ID for another version.
  const other = structuredClone(first);
  other.status = "queried";
  other.query.version = "0.9.0";
  other.locations = [{ lockfile: "Cargo.lock", package_id: "serde-other-version" }];
  report.intelligence.result.packages.push(other);
  // A skipped row never turns query-shaped data into evidence of a sent query.
  report.intelligence.result.packages[0].query = { ecosystem: "npm", name: "not-actually-queried", version: "7" };

  report.ingestion.issues = [{ kind: "blob_limit", path: "some/Cargo.lock" }];
  report.ingestion.omitted_issues = 3;
  report.lockfiles[0].parsed.omitted_issues = 2;

  const node = (index, lockfile, id, name, version) => ({ index, lockfile, package: { id, name, version } });
  report.graph.nodes = [
    node(0, "Cargo.lock", "", null, null),
    node(1, "Cargo.lock", "serde", "serde", "1.0.0"),
    node(2, "Cargo.lock", "serde-second", "serde", "1.0.0"),
    node(3, "Cargo.lock", "serde-other-version", "serde", "0.9.0"),
    node(4, "package-lock.json", "", null, null),
    node(5, "package-lock.json", "node_modules/danger-fixture", "danger-fixture", "4.0.0"),
  ];
  report.graph.affected = [1, 2, 3, 5].map(node => ({ node, advisory_ids: [node === 5 ? "MAL-FIXTURE-1" : id] }));
  report.graph.paths = [
    { node: 1, root: 0, nodes: [0, 1] },
    { node: 2, root: 0, nodes: [0, 2] },
    { node: 3, root: 0, nodes: [0, 3] },
    { node: 5, root: 4, nodes: [4, 5] },
  ];
  return report;
}

export function zeroReport(status) {
  const report = structuredClone(baselineReport);
  report.status = status;
  report.ingestion.status = status === "unsupported" || status === "failed" ? status : "complete";
  const { result } = report.intelligence;
  const queried = { ...result.packages[1], status: "queried", problems: [], withdrawn: [], findings: [] };
  result.packages = status === "complete" ? [queried] : [result.packages[0]];
  result.input_incomplete = status !== "complete";
  report.graph.complete = status === "complete";
  report.graph.issues = [];
  if (status === "failed" || status === "unsupported") {
    report.intelligence = { status: "unavailable" };
    report.graph = null;
    report.lockfiles = [];
  }
  return report;
}

export function largeReport() {
  const report = zeroReport("partial");
  const graph = report.graph;
  const locations = "Cargo.lock";
  graph.nodes = Array.from({ length: 25_000 }, (_, index) => ({
    index,
    lockfile: locations,
    package: { id: index === 0 ? "" : `fixture-${index}`, name: `fixture-${index}`, version: "1.0.0" },
  }));
  graph.edges = graph.nodes.slice(1).map(node => ({ from: 0, to: node.index, resolution: "exact" }));
  graph.roots = [{ node: 0, file: locations }];
  graph.affected = graph.nodes.slice(1, 129).map(node => ({ node: node.index, advisory_ids: ["TEST-LARGE"] }));
  graph.paths = graph.affected.map(({ node }) => ({ node, root: 0, nodes: [0, node] }));
  graph.issues = ["target_limit"];
  report.intelligence.result.packages = graph.nodes.map(node => {
    const query = { ecosystem: "crates.io", name: node.package.name, version: node.package.version };
    return {
      status: "queried", query, package: query,
      locations: [{ lockfile: locations, package_id: node.package.id }],
      skip_reason: null, problems: [], withdrawn: [],
      findings: node.index > 0 && node.index <= 256 ? [{
        id: "TEST-LARGE", category: "vulnerability", records: [], aliases: [], fixed_versions: [],
      }] : [],
    };
  });
  return report;
}


// Read the Rust serializer's JSON directly so the fixture retains the u64
// literal and experiences the same precision boundary as an HTTP response.
export function rustLockfileJson(name) {
  return readFileSync(new URL(`./rust-report-fixtures/${name}.json`, import.meta.url), "utf8");
}

export function rustLockfileReport(name) {
  return JSON.parse(rustLockfileJson(name));
}
