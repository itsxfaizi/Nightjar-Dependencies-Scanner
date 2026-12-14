import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";
import { report, repo, sha } from "./fixtures.mjs";

const profile = await mkdtemp(join(tmpdir(), "nightjar-chrome-"));
const screenshots = process.env.NIGHTJAR_SCREENSHOTS;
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
        if (res.destroyed) return;
        res.writeHead(status, { "Content-Type": "application/json", ...headers });
        res.end(JSON.stringify(value));
      },
    });
    return;
  }
  const asset = req.url?.match(/^\/assets\/[a-zA-Z0-9_-]+\.(js|css|png)$/);
  const path = req.url === "/" ? "/index.html" : asset?.[0];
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
  socket.addEventListener("message", ({ data }) => {
    const event = JSON.parse(data);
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
    assert.deepEqual(await evaluate("[innerWidth,document.documentElement.scrollWidth]"), [width, width]);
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
  await call("Page.navigate", { url: `http://127.0.0.1:${server.address().port}/` });
  await poll(() => evaluate('Boolean(document.querySelector("#scan-form"))'), "React form");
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
  assert.deepEqual(browserErrors, []);
  console.log("PASS browser: themes, keyboard, focus, validation, duplicate guard, cancellation, retry, CSP");
} finally {
  socket?.close();
  server.closeAllConnections();
  server.close();
  if (chrome.exitCode === null && chrome.signalCode === null) {
    const exited = once(chrome, "exit");
    chrome.kill();
    await exited;
  }
  await rm(profile, { recursive: true, force: true });
}
