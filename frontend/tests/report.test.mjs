import assert from "node:assert/strict";
import { test } from "node:test";
import { isScanReport } from "../src/api/scan-contract.ts";
import { indexPaths, pathsFor, summarizeReport } from "../src/features/report/report-model.ts";
import { baselineReport, mixedReport, rustLockfileReport, zeroReport } from "./report-fixtures.mjs";

test("represents the original fixture and keeps findings distinct from coverage gaps", () => {
  assert.ok(isScanReport(baselineReport));
  const summary = summarizeReport(baselineReport);
  assert.deepEqual(summary.counts, { queried: 0, skipped: 2, incomplete: 1, failed: 1 });
  assert.equal(summary.gaps, 4);
  assert.equal(summary.findings.length, 1);
  assert.equal(summary.completeCoverage, false);
});

test("a report cannot signal complete coverage while an input is incomplete", () => {
  for (const status of ["complete", "partial", "unsupported", "failed"]) {
    const report = zeroReport(status);
    assert.ok(isScanReport(report));
    const summary = summarizeReport(report);
    assert.equal(summary.completeCoverage, status === "complete");
    assert.equal(summary.findings.length, 0);
  }
  const report = zeroReport("complete");
  report.intelligence.result.input_incomplete = true;
  assert.equal(summarizeReport(report).completeCoverage, false);
  report.intelligence.result.input_incomplete = false;
  report.graph.complete = false;
  assert.equal(summarizeReport(report).completeCoverage, false);
});

test("paths bind to the affected occurrence even when two versions share an advisory ID", () => {
  const report = mixedReport();
  assert.ok(isScanReport(report));
  const summary = summarizeReport(report);
  assert.equal(summary.vulnerabilities, 2);
  assert.equal(summary.malware, 1);
  const index = indexPaths(report.graph);
  assert.deepEqual(summary.findings.map(({ finding, coverage }) =>
    pathsFor(report.graph, index.get(finding.id), coverage).map(path => path.node)), [[1, 2], [5], [3]]);
});

test("rejects malformed fields the report would render", () => {
  for (const mutate of [
    report => { report.graph.paths[0].nodes[0] = 10_000; },
    report => { report.graph.paths[0].node = 2; },
    report => { report.intelligence.result.packages[1].findings[0].category = "unreviewed"; },
    report => { report.intelligence.result.packages[1].findings[0].records[0].sha256 = false; },
    report => { report.intelligence.result.packages[0].package = "not a coordinate"; },
    report => { report.ingestion.issues = [{ kind: {} }]; },
  ]) {
    const report = mixedReport();
    mutate(report);
    assert.equal(isScanReport(report), false);
  }
});

test("accepts Rust unsupported lockfile reports on both sides of JavaScript's integer boundary", () => {
  for (const version of ["9007199254740991", "9007199254740992", "18446744073709551615"]) {
    const report = rustLockfileReport(`unsupported-${version}`);
    assert.ok(isScanReport(report), version);
    assert.equal(report.status, "unsupported");
    assert.equal(report.lockfiles[0].parsed.issues[0].kind, "unsupported_version");
    assert.equal(summarizeReport(report).completeCoverage, false);
  }
});

test("a Rust mixed-lockfile report keeps the supported lockfile and stays partial", () => {
  const report = rustLockfileReport("mixed");
  assert.ok(isScanReport(report));
  assert.equal(report.status, "partial");
  assert.deepEqual(report.lockfiles.map(({path, parsed}) => [path, parsed.status, parsed.packages.length]), [
    ["Cargo.lock", "valid", 1],
    ["package-lock.json", "unsupported", 0],
  ]);
  assert.equal(summarizeReport(report).completeCoverage, false);
});

test("does not extend the version exception to counters, indexes, or other parse statuses", () => {
  for (const invalid of [-1, 1.5, "9007199254740992", Infinity, 2 ** 64 + 4096]) {
    const report = rustLockfileReport("mixed");
    report.lockfiles[1].parsed.version = invalid;
    assert.equal(isScanReport(report), false, String(invalid));
  }
  for (const mutate of [
    report => { report.lockfiles[1].parsed.status = "valid"; },
    report => { report.lockfiles[1].parsed.omitted_issues = 2 ** 53; },
    report => { report.ingestion.omitted_issues = 2 ** 53; },
    report => {
      report.graph = mixedReport().graph;
      report.graph.paths[0].nodes[0] = 2 ** 53;
    },
  ]) {
    const report = rustLockfileReport("mixed");
    mutate(report);
    assert.equal(isScanReport(report), false);
  }
});
