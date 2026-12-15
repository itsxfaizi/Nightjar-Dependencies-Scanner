import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { report, repo, sha } from "./fixtures.mjs";
import { baselineReport, largeReport, mixedReport, rustLockfileJson, zeroReport } from "./report-fixtures.mjs";

const profile = await mkdtemp(join(tmpdir(), "nightjar-chrome-"));
const screenshots = process.env.NIGHTJAR_SCREENSHOTS;
const axumOrigin = process.env.NIGHTJAR_AXUM_ORIGIN;
const csp = "default-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'";
assert.ok((await readFile("../crates/nightjar-service/src/ui.rs", "utf8")).includes(csp));
const requests = [];

const server = createServer(async (req, res) => {
  res.setHeader("Content-Security-Policy", csp);
  res.setHeader("Cache-Control", "no-store");
  res.setHeader("X-Content-Type-Options", "nosniff");
  res.setHeader("Referrer-Policy", "no-referrer");
  if (req.url === "/api/scan" && req.method === "POST") {
    const parts = [];
    for await (const chunk of req) parts.push(chunk);
    requests.push({
      body: JSON.parse(Buffer.concat(parts)),
      closed: () => res.destroyed,
      respond(status, value, headers = {}) {
        this.respondJson(status, JSON.stringify(value), headers);
      },
      respondJson(status, body, headers = {}) {
        if (res.destroyed) return;
        res.writeHead(status, { "Content-Type": "application/json", ...headers });
        res.end(body);
      },
    });
    return;
  }
  const asset = req.url?.match(/^\/assets\/[a-zA-Z0-9_-]+\.(js|css|png)$/);
  const path = req.url === "/" ? "/index.html" : asset?.[0];
  if (axumOrigin && path && req.method === "GET") {
    // In Axum mode only scan responses are fixtures. Forward the shell and
    // every asset with the headers emitted by the production binary.
    try {
      const upstream = await fetch(new URL(req.url, axumOrigin), { redirect: "error" });
      const headers = Object.fromEntries([...upstream.headers].filter(([name]) =>
        !["connection", "keep-alive", "transfer-encoding"].includes(name)));
      res.writeHead(upstream.status, headers).end(Buffer.from(await upstream.arrayBuffer()));
    } catch {
      res.writeHead(502).end();
    }
    return;
  }
  const type = asset
    ? { js: "text/javascript", css: "text/css", png: "image/png" }[asset[1]]
    : "text/html";
  try {
    if (req.method !== "GET" || !path) throw new Error("Unknown static asset");
    const bytes = await readFile(new URL(`../dist${path}`, import.meta.url));
    res.writeHead(200, { "Content-Type": type }).end(bytes);
  } catch {
    res.writeHead(404).end();
  }
});

async function poll(fn, label) {
  for (let i = 0; i < 120; i++) {
    const value = await fn();
    if (value) return value;
    await delay(50);
  }
  throw new Error(`Timed out waiting for ${label}`);
}

server.listen(0, "127.0.0.1");
await once(server, "listening");
const chrome = spawn(process.env.NIGHTJAR_CHROME || "google-chrome", [
  "--headless", "--no-sandbox", "--disable-background-networking", "--no-first-run",
  "--remote-debugging-port=0", `--user-data-dir=${profile}`, "about:blank",
], { stdio: "ignore" });
let socket;
try {
  await once(chrome, "spawn");
  const port = await poll(async () => {
    try {
      return (await readFile(join(profile, "DevToolsActivePort"), "utf8")).split("\n")[0];
    } catch (error) {
      if (error.code !== "ENOENT") throw error;
      return null;
    }
  }, "Chrome debugging endpoint");

  const res = await fetch(`http://127.0.0.1:${port}/json/list`);
  const [page] = await res.json();
  socket = new WebSocket(page.webSocketDebuggerUrl);
  await once(socket, "open");
  let nextId = 0;
  const pending = new Map();
  const browserErrors = [];
  const seenUrls = new Set();
  socket.addEventListener("message", ({ data }) => {
    const event = JSON.parse(data);
    if (event.method === "Network.requestWillBeSent") seenUrls.add(event.params.request.url);
    if (event.method === "Runtime.exceptionThrown" ||
        (event.method === "Log.entryAdded" && event.params.entry.source === "security")) {
      browserErrors.push(event.params);
    }
    pending.get(event.id)?.(event);
    pending.delete(event.id);
  });
  function call(method, params = {}) {
    return new Promise((resolve, reject) => {
      const id = ++nextId;
      pending.set(id, ({ error, result }) => error ? reject(new Error(error.message)) : resolve(result));
      socket.send(JSON.stringify({ id, method, params }));
    });
  }
  async function evaluate(expression) {
    const { result, exceptionDetails } = await call("Runtime.evaluate", {
      expression, returnByValue: true, awaitPromise: true,
    });
    if (exceptionDetails) throw new Error(exceptionDetails.exception?.description ?? expression);
    return result.value;
  }
  async function key(name, code) {
    const event = { key: name, code: name, windowsVirtualKeyCode: code };
    await call("Input.dispatchKeyEvent", { ...event, type: "keyDown", ...(name === "Enter" ? { text: "\r" } : {}) });
    await call("Input.dispatchKeyEvent", { ...event, type: "keyUp" });
  }
  async function fill(id, text) {
    const element = `document.getElementById(${JSON.stringify(id)})`;
    await evaluate(`${element}.focus(); ${element}.select(); true`);
    if (text) await call("Input.insertText", { text });
    else await key("Backspace", 8);
  }
  async function theme(width, height, mode) {
    await call("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: width < 500 });
    await call("Emulation.setEmulatedMedia", {
      features: [{ name: "prefers-color-scheme", value: mode }, { name: "prefers-reduced-motion", value: "reduce" }],
    });
    assert.equal(await evaluate("getComputedStyle(document.documentElement).colorScheme"), mode);
    assert.equal(await evaluate('getComputedStyle(document.querySelector(".brand-mark")).filter'),
      mode === "light" ? "invert(1) hue-rotate(180deg)" : "none");
    assert.deepEqual(await evaluate("[innerWidth,document.documentElement.scrollWidth === document.documentElement.clientWidth]"), [width, true]);
  }
  async function shot(name) {
    if (!screenshots) return;
    await mkdir(screenshots, { recursive: true });
    await evaluate("document.fonts.ready.then(() => new Promise(resolve => requestAnimationFrame(() => resolve(true))))");
    const { data } = await call("Page.captureScreenshot", { format: "png", fromSurface: true });
    await writeFile(join(screenshots, name + ".png"), Buffer.from(data, "base64"));
  }
  const status = text => poll(() => evaluate(`document.querySelector("#status").textContent.includes(${JSON.stringify(text)})`), text);
  const alert = text => poll(() => evaluate(`document.querySelector("#scan-error").textContent.includes(${JSON.stringify(text)})`), text);
  const request = index => poll(() => requests[index], `request ${index + 1}`);

  await call("Log.enable");
  await call("Runtime.enable");
  await call("Page.enable");
  await call("Network.enable");
  if (axumOrigin) {
    await call("Page.navigate", { url: axumOrigin });
    await poll(() => evaluate('Boolean(document.querySelector("#scan-form"))'), "production Axum form");
    if (process.env.NIGHTJAR_LIVE_BROWSER_SCAN === "1") {
      await fill("repository", "https://github.com/BurntSushi/ripgrep");
      const pinned = "3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f";
      await fill("commit", pinned);
      await key("Enter", 13);
      const deadline = Date.now() + 38_000;
      let observed = "";
      while (!observed && Date.now() < deadline) {
        await delay(100);
        observed = await evaluate('document.querySelector("#results")?.textContent || document.querySelector("#scan-error")?.textContent || ""');
      }
      assert.match(observed, new RegExp(pinned));
      assert.match(observed, /advisory coverage/i);
      console.log("PASS live pinned scan submitted from the Axum-served React page");
    }
  }
  const fixtureOrigin = `http://127.0.0.1:${server.address().port}`;
  await call("Page.navigate", { url: fixtureOrigin });
  await poll(() => evaluate(`location.origin === ${JSON.stringify(fixtureOrigin)} &&
    Boolean(document.querySelector("#scan-form"))`), "React form");
  for (const [name, width, height] of [["desktop", 1440, 960], ["mobile", 390, 844]]) {
    for (const mode of ["dark", "light"]) {
      await theme(width, height, mode);
      await shot(`${name}-${mode}-idle`);
    }
  }
  await theme(1440, 960, "dark");

  const tabStops = [];
  for (let i = 0; i < 5; i++) {
    await key("Tab", 9);
    tabStops.push(await evaluate("document.activeElement.id || document.activeElement.className"));
  }
  assert.deepEqual(tabStops, ["skip-link", "brand", "repository", "commit", "scan-submit"]);
  assert.deepEqual(await evaluate('[...document.querySelectorAll("input")].map(x => x.labels[0].textContent)'), [
    "Repository URL", "Commit SHA (optional)",
  ]);

  for (const suffix of ["?ref=main", "#readme", ".git"]) {
    await fill("repository", repo + suffix);
    await key("Enter", 13);
    assert.equal(await evaluate('document.activeElement.id'), "repository");
    await poll(() => evaluate('document.querySelector("#repository").getAttribute("aria-invalid") === "true"'), "repository field error");
  }
  await shot("desktop-dark-validation");
  await fill("repository", repo);
  await fill("commit", "bad");
  await key("Enter", 13);
  assert.equal(await evaluate("document.activeElement.id"), "commit");
  assert.equal(requests.length, 0);

  await fill("commit", sha);
  await evaluate('const form = document.querySelector("#scan-form"); form.requestSubmit(); form.requestSubmit(); true');
  const held = await request(0);
  assert.deepEqual(held.body, { repository: repo, commit: sha });
  await status("Checking GitHub");
  assert.equal(await evaluate('document.querySelector("#scan-form").getAttribute("aria-busy")'), "true");
  assert.equal(await evaluate('[...document.querySelectorAll("form input, form button")].every(x => x.disabled)'), true);
  assert.equal(requests.length, 1);
  await shot("desktop-dark-loading");

  assert.equal(await evaluate('document.activeElement.className'), "cancel-scan");
  await key("Enter", 13);
  await status("Stopped waiting");
  assert.equal(await evaluate("document.activeElement.id"), "scan-submit");

  await fill("commit", "");
  await key("Enter", 13);
  const retry = await request(1);
  assert.deepEqual(retry.body, { repository: repo });
  await poll(held.closed, "browser aborting the first HTTP request");
  retry.respond(200, report);
  await poll(() => evaluate('document.activeElement.id === "results-title"'), "result focus");
  held.respond(200, { ...report, status: "failed" });
  assert.match(await evaluate('document.querySelector("#results").textContent'), /Partial — incomplete coverage/);
  await theme(390, 844, "light");
  await evaluate("scrollTo(0,0); true");
  await shot("mobile-light-success");
  await theme(1440, 960, "dark");

  await fill("repository", repo);
  await key("Enter", 13);
  assert.equal(await evaluate('document.querySelector("#results") === null'), true);
  const failure = await request(2);
  failure.respond(429, { error: "scan_rate_limited", message: '<img src="/bad">Try again later.' }, { "Retry-After": "11" });
  await alert("Retry after 11 seconds.");
  assert.equal(await evaluate('document.querySelector("#scan-error img") === null'), true);
  assert.match(await evaluate('document.querySelector("#scan-error").textContent'), /<img/);
  assert.equal(await evaluate("document.activeElement.id"), "scan-submit");
  await shot("desktop-dark-rate-limit");

  await key("Enter", 13);
  const final = await request(3);
  assert.equal(await evaluate('document.querySelector("#scan-error").textContent'), "");
  final.respond(200, { ...report, schema_version: 99 });
  await alert("invalid or unsupported report");

  const providerFailure = requests.length;
  await key("Enter", 13);
  (await request(providerFailure)).respond(502, {
    error: "upstream_error", message: "The repository service could not be reached.",
  });
  await alert("upstream_error");
  assert.equal(await evaluate('document.querySelector("#results") === null'), true);
  async function showReport(payload) {
    const index = requests.length;
    await evaluate('document.querySelector("#scan-submit").focus(); true');
    await key("Enter", 13);
    const response = await request(index);
    await evaluate("window.reportStart = performance.now(); true");
    if (typeof payload === "string") response.respondJson(200, payload);
    else response.respond(200, payload);
    await poll(() => evaluate('document.activeElement.id === "results-title"'), "new report focus");
  }

  const reportText = () => evaluate('document.querySelector("#report").textContent');
  await showReport(baselineReport);
  let text = await reportText();
  for (const value of [
    "Partial — incomplete coverage · 1 finding (1 vulnerability)",
    "4 coverage entries: 0 queried, 2 skipped, 1 incomplete, 1 failed. 4 gaps require review.",
    "revision mismatch for RUSTSEC-0000-0001", "RUSTSEC-0000-0001 (modified 2025-01-02T03:04:05Z)",
    "depth_limited — the depth limit was reached", "path_limit — the path limit was reached",
    "unsupported_field · checksum (Cargo.lock)", "Explicit unknowns",
    "Severity: unknown", "Confidence: unknown", "Runtime reachability: unknown", "Heuristics: not evaluated",
    "blob " + "c".repeat(40), "Tree " + "b".repeat(40),
  ]) assert.ok(text.includes(value), value);
  assert.ok(text.includes('<img src=x onerror=window.__xss=1>'));
  assert.equal(await evaluate('Boolean(document.querySelector("#report img")) || window.__xss === 1'), false);
  const baseline = await evaluate(`[...document.querySelectorAll(".coverage-entry")].map(node =>
    Object.fromEntries([...node.querySelectorAll("dt")].map(dt => [dt.textContent,dt.nextElementSibling.textContent])))`);
  assert.equal(baseline[0].Package, "skipped-pkg@1.2.3");
  assert.equal(baseline[0].Query, "Not sent");
  assert.equal(baseline[1].Query, "crates.io:serde@1.0.0");
  assert.equal(baseline[1].Package, "serde@1.0.0 (from query)");
  assert.equal(baseline[3].Package, "Unavailable");

  for (const name of ["complete", "partial", "unsupported", "failed"]) {
    await showReport(zeroReport(name));
    text = await reportText();
    assert.ok(text.includes("0 findings"));
    assert.equal(text.includes("No matching advisories"), name === "complete");
    assert.equal(text.includes("No findings recorded"), name !== "complete");
    if (name !== "complete") assert.match(text, /Vulnerability status remains uncertain/);
    if (name === "unsupported") assert.match(text, /Unsupported — no supported inputs/);
    if (name === "failed") assert.match(text, /Failed — no trustworthy result/);
  }

  await showReport(rustLockfileJson("unsupported-18446744073709551615"));
  text = await reportText();
  assert.match(text, /Unsupported — no supported inputs/);
  assert.match(text, /unsupported_version/);
  assert.doesNotMatch(text, /184467440737095/);

  await showReport(rustLockfileJson("mixed"));
  text = await reportText();
  assert.match(text, /Partial — incomplete coverage/);
  assert.match(text, /Lockfiles \(2\)/);
  assert.doesNotMatch(text, /900719925474099/);
  assert.deepEqual(await evaluate(`[...document.querySelectorAll(".lockfile-table tbody tr")].map(row => [
    row.cells[0].querySelector("code").textContent, row.cells[1].textContent, row.cells[2].textContent,
  ])`), [["Cargo.lock", "valid", "1"], ["package-lock.json", "unsupported", "0"]]);

  await showReport(mixedReport());
  text = await reportText();
  for (const value of [
    "3 findings (1 published malware, 2 vulnerabilities)", "No fixed versions recorded",
    "from advisory metadata; not a verified upgrade", "ALIAS-MAL-1",
    "parse issue(s) omitted", "3 ingestion issue(s) omitted", "some/Cargo.lock",
  ]) assert.ok(text.includes(value), value);
  assert.ok(!text.includes("not-actually-queried"));
  await evaluate('document.querySelector(".banner-link").focus(); true');
  await key("Enter", 13);
  assert.equal(await evaluate("document.activeElement.id"), "advisory-coverage");
  const firstFinding = 'document.querySelector(".finding")';
  await evaluate(firstFinding + '.querySelector("summary").focus(); true');
  await key("Enter", 13);
  await poll(() => evaluate(firstFinding + '.textContent.includes("Cargo.lock · serde-second")'), "keyboard disclosure of both occurrences");
  for (const label of ["Source records", "Dependency paths"]) {
    await evaluate(`[...${firstFinding}.querySelectorAll("summary")].find(node => node.textContent.startsWith(${JSON.stringify(label)})).focus(); true`);
    await key("Enter", 13);
  }
  await poll(() => evaluate(firstFinding + '.querySelectorAll(".path").length === 2'), "affected paths");
  text = await evaluate(firstFinding + ".textContent");
  assert.match(text, /SHA-256 a{64}/);
  assert.match(text, /SEMVER · introduced 0 · fixed 1.0.1/);
  assert.doesNotMatch(text, /serde@0.9.0/);
  for (const [name, width, height] of [["desktop", 1440, 960], ["mobile", 390, 844]]) {
    for (const mode of ["dark", "light"]) {
      await theme(width, height, mode);
      await evaluate('document.querySelector("#results").scrollIntoView(); true');
      await shot(`${name}-${mode}-report`);
    }
  }

  await theme(1440, 960, "dark");
  const large = largeReport();
  await evaluate(`window.reportTasks = [];
    new PerformanceObserver(list => window.reportTasks.push(...list.getEntries().map(task =>
      [task.startTime, task.duration]))).observe({type:"longtask"}); true`);
  const measurements = [];
  for (let run = 0; run < 3; run++) {
    await showReport(large);
    const initial = await evaluate(`new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(() =>
      resolve({ms: Math.round(performance.now() - window.reportStart),
        nodes: document.querySelectorAll("#report *").length,
        findings: document.querySelectorAll(".finding").length,
        coverage: document.querySelectorAll(".coverage-entry").length,
        longestTaskMs: Math.max(0, ...window.reportTasks.filter(([time]) =>
          time >= window.reportStart).map(([, duration]) => duration))}))))`);
    assert.equal(initial.findings, 20);
    assert.equal(initial.coverage, 0);
    assert.ok(initial.nodes < 1500, JSON.stringify(initial));
    assert.match(await reportText(), /25000 coverage entries: 25000 queried/);
    assert.match(await reportText(), /fixture-1@1.0.0/);

    await evaluate(`window.pageStart = performance.now();
      document.querySelector('[aria-label="Next findings page"]').click(); true`);
    await poll(() => evaluate('document.activeElement.textContent.includes("Findings: 21–40 of 256")'), "findings pager focus");
    assert.match(await reportText(), /fixture-21@1.0.0/);
    const findingPageMs = await evaluate("Math.round(performance.now() - window.pageStart)");

    await evaluate(`window.pageStart = performance.now();
      document.querySelector('[aria-labelledby="advisory-coverage"] summary').focus(); true`);
    await key("Enter", 13);
    await poll(() => evaluate('document.querySelectorAll(".coverage-entry").length === 20'), "limit coverage rows");
    const coverageOpenMs = await evaluate("Math.round(performance.now() - window.pageStart)");
    await evaluate(`document.querySelector('[aria-label="Next coverage entries page"]').focus(); true`);
    await key("Enter", 13);
    await poll(() => evaluate('document.activeElement.textContent.includes("Coverage entries: 21–40 of 25000")'), "coverage pager focus");
    assert.equal(await evaluate('document.querySelectorAll(".coverage-entry").length'), 20);
    assert.ok(await evaluate('document.querySelectorAll("#report *").length') < 2600);
    measurements.push({ ...initial, findingPageMs, coverageOpenMs });
  }
  console.log("LARGE REPORT", JSON.stringify({ bytes: Buffer.byteLength(JSON.stringify(large)), runs: measurements }));
  assert.deepEqual(browserErrors, []);
  const allowed = new Set([fixtureOrigin, axumOrigin]);
  assert.deepEqual([...seenUrls].filter(url => /^https?:/.test(url) && !allowed.has(new URL(url).origin)), []);
  if (axumOrigin) console.log("PASS production Axum assets, CSP and local-only browser requests");
  console.log("PASS browser: scan lifecycle, report semantics, paths, disclosures, keyboard, paging, themes and CSP");
} finally {
  socket?.close();
  server.closeAllConnections();
  server.close();
  if (chrome.exitCode === null && chrome.signalCode === null) {
    const exited = once(chrome, "exit");
    chrome.kill();
    await exited;
  }
  await rm(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
}
