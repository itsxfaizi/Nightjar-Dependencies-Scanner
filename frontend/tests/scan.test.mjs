import assert from "node:assert/strict";
import { once } from "node:events";
import { createServer } from "node:http";
import { test } from "node:test";
import { requestScan, SCAN_TIMEOUT_MS } from "../src/api/scan-client.ts";
import { isRepository, isScanReport } from "../src/api/scan-contract.ts";
import { validateScan } from "../src/features/scan/validation.ts";
import { repo, report, sha } from "./fixtures.mjs";

test("validator mirrors the Rust owner, repository and SHA grammar", () => {
  for (const value of [
    "http://github.com/a/b", "HTTPS://github.com/a/b", "https://github.com/a/b?ref=main",
    "https://github.com/a/b#readme", "https://github.com/a/b.Git", "https://github.com/a/%62",
    "https://github.com/a/b/c", "https://github.com/a/.", "https://github.com/a/..",
    "https://github.com/-a/b", "https://github.com/a-/b", "https://github.com/a_/b",
    "https://github.com:443/a/b", "https://github.com.evil.test/a/b",
    "https://user@github.com/a/b", "https://github.com/a\n/b", "https://github.com/é/b",
    `https://github.com/${"a".repeat(40)}/b`, `https://github.com/a/${"b".repeat(101)}`,
  ]) {
    assert.equal(isRepository(value), false, value);
    assert.ok(validateScan(value, "").errors?.repository, value);
  }
  const longest = `https://GITHUB.COM/${"a".repeat(39)}/${"b".repeat(100)}`;
  assert.ok(isRepository(longest));
  assert.deepEqual(validateScan(` ${longest}/// `, ` ${sha.toUpperCase()} `), {
    request: { repository: longest, commit: sha.toUpperCase() },
  });
  assert.deepEqual(validateScan(repo, " "), { request: { repository: repo } });
  for (const value of [sha.slice(1), sha + "a", "g".repeat(40)]) {
    assert.ok(validateScan(repo, value).errors?.commit);
  }
});

test("validates v1 report envelopes and preserves opaque report data", () => {
  for (const status of ["complete", "partial", "unsupported", "failed"]) {
    assert.ok(isScanReport({ ...report, status, addedField: true }));
  }
  assert.ok(isScanReport({ ...report, graph: null, intelligence: { status: "unavailable" } }));
  for (const value of [
    null, { ...report, status: "clean" }, { ...report, schema_version: 2 },
    { ...report, ingestion: { ...report.ingestion, commit: "missing" } },
    { ...report, ingestion: { ...report.ingestion, files: null } },
    { ...report, graph: { ...report.graph, edges: null } },
    { ...report, intelligence: { ...report.intelligence, result: null } },
    { ...report, lockfiles: [null] },
  ]) assert.equal(isScanReport(value), false);
});

test("client exchanges real HTTP requests with the scan contract", async (t) => {
  let nextResponse = () => assert.fail("response fixture missing");
  const server = createServer((req, res) => void nextResponse(req, res));
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  t.after(() => {
    server.closeAllConnections();
    return new Promise(resolve => server.close(resolve));
  });
  const origin = `http://127.0.0.1:${server.address().port}`;
  const nativeFetch = globalThis.fetch;
  t.mock.method(globalThis, "fetch", (path, init) => {
    assert.equal(path, "/api/scan");
    assert.equal(init.mode, "same-origin");
    assert.equal(init.redirect, "error");
    return nativeFetch(origin + path, init);
  });

  const request = { repository: repo, commit: sha };
  const scan = (signal = new AbortController().signal, timeout) => requestScan(request, signal, timeout);
  function send(status, body, headers = {}) {
    nextResponse = async (req, res) => {
      assert.equal(req.method, "POST");
      assert.equal(req.headers.accept, "application/json");
      assert.equal(req.headers["content-type"], "application/json");
      const chunks = [];
      for await (const part of req) chunks.push(part);
      assert.deepEqual(JSON.parse(Buffer.concat(chunks)), request);
      res.writeHead(status, { "Content-Type": "application/json; charset=utf-8", ...headers });
      res.end(body);
    };
  }

  send(200, JSON.stringify(report));
  assert.deepEqual(await scan(), { kind: "success", report });
  for (const [status, error, header, expected] of [
    [400, "invalid_request", undefined, null],
    [422, "report_limit", undefined, null],
    [422, "scan_limit", undefined, null],
    [429, "scan_rate_limited", "21", 21],
    [429, "upstream_rate_limited", "3600", 300],
    [429, "upstream_rate_limited", "later", null],
    [429, "upstream_rate_limited", undefined, null],
    [502, "upstream_error", undefined, null],
    [502, "upstream_redirect", undefined, null],
    [503, "scan_busy", "1", 1],
    [503, "temporarily_unavailable", undefined, null],
    [504, "scan_timeout", undefined, null],
    [504, "upstream_timeout", undefined, null],
  ]) {
    send(status, JSON.stringify({ error, message: "Server detail" }), header ? { "Retry-After": header } : {});
    assert.deepEqual(await scan(), { kind: "http", status, error, message: "Server detail", retryAfter: expected });
  }
  send(502, "<h1>Bad gateway</h1>", { "Content-Type": "text/html" });
  assert.deepEqual(await scan(), {
    kind: "http", status: 502, error: null, message: "The scan request failed with HTTP 502.", retryAfter: null,
  });
  for (const [body, headers] of [
    ["not JSON", {}],
    [JSON.stringify({ ...report, schema_version: 2 }), {}],
    [JSON.stringify(report), { "Content-Type": "text/plain" }],
  ]) {
    send(200, body, headers);
    assert.deepEqual(await scan(), { kind: "malformed" });
  }

  nextResponse = (req) => req.socket.destroy();
  assert.deepEqual(await scan(), { kind: "network" });
  nextResponse = (_req, res) => {
    res.writeHead(200, { "Content-Type": "application/json" });
    res.write("{");
  };
  assert.equal(SCAN_TIMEOUT_MS, 36_000);
  assert.deepEqual(await scan(undefined, 100), { kind: "timeout" });
  const cancel = new AbortController();
  const load = scan(cancel.signal);
  cancel.abort();
  assert.deepEqual(await load, { kind: "cancelled" });
});
