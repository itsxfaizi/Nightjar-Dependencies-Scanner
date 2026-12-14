"use strict";

const form = document.getElementById("scan-form");
const repositoryInput = document.getElementById("repository");
const commitInput = document.getElementById("commit");
const repositoryError = document.getElementById("repository-error");
const commitError = document.getElementById("commit-error");
const status = document.getElementById("status");
const statusText = document.getElementById("status-text");
const scanError = document.getElementById("scan-error");
const results = document.getElementById("results");
const resultsTitle = document.getElementById("results-title");
const reportRoot = document.getElementById("report");

const STATES = {
  complete: {
    label: "Complete scan",
    tone: "complete",
    note: "",
  },
  partial: {
    label: "Partial — incomplete coverage",
    tone: "partial",
    note: "",
  },
  unsupported: {
    label: "Unsupported — no supported inputs",
    tone: "unsupported",
    note: "No supported lockfile input was processed. Absence of findings is not a clean result.",
  },
  failed: {
    label: "Failed — no trustworthy result",
    tone: "failed",
    note: "The scan failed or coverage cannot be trusted. No clean conclusion is available.",
  },
};

function el(tag, className, text, children) {
  const node = document.createElement(tag);
  if (className) {
    node.className = className;
  }
  if (text !== undefined && text !== null) {
    node.textContent = String(text);
  }
  if (children !== undefined && children !== null) {
    for (const child of children) {
      if (typeof child === "string") {
        node.append(child);
      } else if (child) {
        node.append(child);
      }
    }
  }
  return node;
}

function panel(title, ...children) {
  const section = el("section", "panel");
  section.append(el("h3", null, title));
  section.append(...children);
  return section;
}

function meta(pairs) {
  const list = el("dl", "meta");
  for (const [key, value, ddClass] of pairs) {
    const term = el("dt", null, key);
    const description = el("dd", ddClass || null);
    if (value instanceof Node) {
      description.append(value);
    } else {
      description.textContent = String(value);
    }
    list.append(term, description);
  }
  return list;
}

function list(items) {
  if (!items || items.length === 0) {
    return el("p", "muted", "None recorded.");
  }
  const ul = el("ul");
  for (const item of items) {
    ul.append(el("li", null, item));
  }
  return ul;
}

const ERROR_HINTS = {
  scan_busy: "Wait a moment and retry.",
  upstream_rate_limited: "Retry after the rate-limit window resets.",
  upstream_timeout: "Try a smaller repository or pin an exact 40-character commit SHA.",
  repository_not_found: "Verify the owner, repository name, and optional commit SHA.",
  repository_not_public: "Only public GitHub repositories are supported.",
  invalid_request: "Check the repository URL and optional 40-character commit SHA.",
  request_too_large: "Keep the request JSON under 8 KiB.",
  temporarily_unavailable: "Try again shortly; the service is at capacity.",
  upstream_error: "The repository service could not be reached. Try again shortly.",
  upstream_response_too_large: "The repository response exceeded its limit; try a smaller repository or an exact commit.",
  upstream_malformed_response: "The repository service returned an invalid response; try again.",
  upstream_redirect: "Repository moved; use its current URL.",
  request_body_timeout: "The request body took too long to read; shorten the request.",
  request_body_read_failed: "The request body could not be read; check the connection and try again.",
  unsupported_media_type: "The scan endpoint expected a JSON request.",
};

function showError(message, code) {
  scanError.replaceChildren();
  const hint = code && ERROR_HINTS[code]
    ? ` ${ERROR_HINTS[code]}`
    : code
      ? " Try again, or check the repository URL and optional commit SHA."
      : "";
  scanError.append(el("p", "error-primary", `${message}${hint}`));
  if (code) {
    scanError.append(el("p", "error-code small muted", undefined, ["Error code: ", el("code", null, code)]));
  }
  scanError.hidden = false;
}

function panelWide(title, ...children) {
  const section = panel(title, ...children);
  section.classList.add("panel-wide");
  return section;
}

function clearErrors() {
  for (const input of [repositoryInput, commitInput]) {
    input.removeAttribute("aria-invalid");
  }
  for (const node of [repositoryError, commitError, scanError]) {
    node.replaceChildren();
    node.hidden = true;
  }
}

function fieldError(input, node, message) {
  node.textContent = message;
  node.hidden = false;
  input.setAttribute("aria-invalid", "true");
}

function setBusy(busy) {
  for (const input of [repositoryInput, commitInput]) {
    input.disabled = busy;
  }
  const submit = document.getElementById("scan-submit");
  const submitText = document.getElementById("scan-submit-text") || submit;
  submit.disabled = busy;
  submitText.textContent = busy ? "Scanning…" : "Scan repository";
  form.setAttribute("aria-busy", busy ? "true" : "false");
  if (busy) {
    status.hidden = false;
    statusText.textContent = "Checking GitHub and advisory metadata.";
  } else {
    status.hidden = true;
  }
}

function normalizeRepository(value) {
  return value.trim().replace(/\/+$/, "");
}

function validate() {
  clearErrors();
  const repository = normalizeRepository(repositoryInput.value);
  const commit = commitInput.value.trim();
  let valid = true;

  if (!/^https:\/\/github\.com\/[^/\s]+\/[^/\s]+$/i.test(repository)) {
    fieldError(
      repositoryInput,
      repositoryError,
      "Enter a canonical https://github.com/owner/repository URL.",
    );
    valid = false;
  }
  if (commit && !/^[0-9a-fA-F]{40}$/.test(commit)) {
    fieldError(
      commitInput,
      commitError,
      "Enter a full 40-character commit SHA, or leave it empty.",
    );
    valid = false;
  }
  if (!valid) {
    const first = repositoryError.hidden ? commitError : repositoryError;
    (first === repositoryError ? repositoryInput : commitInput).focus();
  }
  return { repository, commit, valid };
}

async function runScan(payload) {
  setBusy(true);
  results.hidden = true;
  scanError.replaceChildren();
  scanError.hidden = true;
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 36000);

  try {
    const response = await fetch("/api/scan", {
      method: "POST",
      headers: { Accept: "application/json", "Content-Type": "application/json" },
      body: JSON.stringify(payload),
      signal: controller.signal,
    });
    let data = null;
    try {
      data = await response.json();
    } catch (_) {
      data = null;
    }
    if (!response.ok) {
      const message = data && data.message
        ? data.message
        : `The scan request failed with HTTP ${response.status}.`;
      showError(message, data && data.error);
      return;
    }
    renderReport(data);
  } catch (error) {
    if (error && error.name === "AbortError") {
      showError(
        "The browser stopped waiting for the scan. Try a smaller repository or an exact commit.",
      );
    } else {
      showError("The scan could not be completed. Check the connection and try again.");
    }
  } finally {
    clearTimeout(timer);
    setBusy(false);
  }
}

function categoryLabel(category) {
  return category === "published_malware" ? "Published malware" : "Vulnerability";
}

function findingPaths(graph, finding) {
  if (!graph || !Array.isArray(graph.paths) || !Array.isArray(graph.affected)) {
    return [];
  }
  const affected = new Set();
  for (const entry of graph.affected) {
    if (entry && Array.isArray(entry.advisory_ids) && entry.advisory_ids.includes(finding.id)) {
      affected.add(entry.node);
    }
  }
  if (affected.size === 0) {
    return [];
  }
  const seen = new Set();
  const paths = [];
  for (const path of graph.paths) {
    if (!path || !Array.isArray(path.nodes)) {
      continue;
    }
    if (!path.nodes.some((node) => affected.has(node))) {
      continue;
    }
    const key = path.nodes.join(">");
    if (seen.has(key)) {
      continue;
    }
    seen.add(key);
    paths.push(path);
  }
  return paths;
}

function hopLabel(graph, index, includeLockfile) {
  const node = graph.nodes[index];
  if (!node) {
    return `node ${index}`;
  }
  const pkg = node.package || {};
  const base = !pkg.id
    ? "root"
    : `${pkg.name || pkg.id}@${pkg.version || "unknown version"}`;
  return includeLockfile && node.lockfile ? `${base} (${node.lockfile})` : base;
}

function renderPath(graph, path) {
  const lockfiles = new Set(
    path.nodes.map((idx) => (graph.nodes[idx] && graph.nodes[idx].lockfile) || ""),
  );
  const sharedLockfile = lockfiles.size === 1 ? [...lockfiles][0] : "";
  const box = el("div", "path");
  const spoken = [];
  if (sharedLockfile) {
    box.append(el("span", "path-lockfile", sharedLockfile));
    spoken.push(sharedLockfile);
  }
  path.nodes.forEach((node, idx) => {
    if (idx > 0) {
      box.append(el("span", "path-sep", "→"));
      box.lastChild.setAttribute("aria-hidden", "true");
      spoken.push("→");
    }
    const label = hopLabel(graph, node, !sharedLockfile);
    box.append(el("span", "path-hop", label));
    spoken.push(label);
  });
  box.setAttribute("role", "group");
  box.setAttribute("aria-label", spoken.join(" "));
  return box;
}

function recordText(record) {
  const parts = [record.id];
  if (record.modified) {
    parts.push(`modified ${record.modified}`);
  }
  if (record.aliases && record.aliases.length > 0) {
    parts.push(`aliases ${record.aliases.join(", ")}`);
  }
  return parts.join(" · ");
}

function renderFinding(graph, finding) {
  const article = el("article", "finding");
  const query = finding.query || {};
  const packageHeading = query.name
    ? `${query.name}@${query.version || "unknown version"}`
    : finding.id;

  const head = el("div", "finding-head");
  head.append(el("h3", null, packageHeading));
  head.append(
    el(
      "span",
      `badge ${finding.category === "published_malware" ? "malware" : "vulnerability"}`,
      categoryLabel(finding.category),
    ),
  );
  article.append(head);

  const locations = finding.locations || [];
  const lines = locations.map(
    (location) => `${location.lockfile} · ${location.package_id}`,
  );
  const fixedVersions = finding.fixed_versions && finding.fixed_versions.length > 0
    ? finding.fixed_versions
    : [];
  if (fixedVersions.length > 0) {
    article.append(el(
      "div",
      "fixed-versions",
      undefined,
      [
        el("span", "fixed-label", "Fixed in"),
        el("span", "fixed-versions-list", fixedVersions.join(", ")),
        el("span", "fixed-note small muted", "from advisory metadata; not a verified upgrade"),
      ],
    ));
  }

  const pairs = [
    ["Advisory ID", el("code", null, finding.id)],
  ];
  if (finding.aliases && finding.aliases.length > 0) {
    pairs.push(["Aliases", el("code", null, finding.aliases.join(", "))]);
  }
  if (fixedVersions.length === 0) {
    pairs.unshift(["Recorded fixed versions", "No fixed versions recorded", "meta-muted"]);
  }
  pairs.push(
    ["Occurrences", lines.length > 0 ? lines.join("; ") : "Not recorded"],
    ["Records", finding.records && finding.records.length > 0 ? String(finding.records.length) : "0"],
  );
  article.append(meta(pairs));

  if (finding.records && finding.records.length > 0) {
    const ul = el("ul", "records");
    for (const record of finding.records) {
      const li = el("li");
      li.append(el("strong", null, recordText(record)));
      if (record.sha256) {
        li.append(el("div", "hash small muted", `SHA-256 ${record.sha256}`));
      }
      ul.append(li);
    }
    article.append(el("h4", null, "Source records"), ul);
  }

  const paths = findingPaths(graph, finding);
  if (paths.length > 0) {
    const heading = el("h4", null, "Dependency paths");
    const boxes = paths.map((path) => renderPath(graph, path));
    article.append(heading, ...boxes);
  } else {
    article.append(
      el("p", "muted small", "No dependency path recovered for this finding."),
    );
  }
  return article;
}

const COVERAGE_STATUS_LABELS = {
  queried: "Queried",
  skipped: "Skipped",
  incomplete: "Incomplete",
  failed: "Failed",
};

const SKIP_REASON_LABELS = {
  ineligible_origin: "ineligible origin (not a supported registry source)",
  unverified_origin: "unverified origin",
  uncertain_identity: "uncertain package identity",
  uncertain_version: "uncertain version",
  budget: "advisory budget exhausted",
};

const GRAPH_ISSUE_EXPLANATIONS = {
  node_limit: "the graph node limit was reached; some dependencies may be omitted",
  edge_limit: "the graph edge limit was reached; some relationships may be omitted",
  clone_byte_limit: "the graph clone byte limit was reached; input data may be incomplete",
  root_limit: "the root limit was reached; some roots may be omitted",
  target_limit: "the target limit was reached; some dependency targets may be omitted",
  work_limit: "the graph work limit was reached; traversal may be incomplete",
  depth_limit: "the depth limit was reached; deeper dependency paths may be omitted",
  depth_limited: "the depth limit was reached; deeper dependency paths may be omitted",
  path_limit: "the path limit was reached; some dependency paths may be omitted",
  missing_root: "a declared root could not be resolved",
  ambiguous_root: "multiple roots match; root selection is ambiguous",
  missing_link_target: "a dependency link target is missing",
  ambiguous_link_target: "a dependency link target is ambiguous",
  missing_dependency_target: "a dependency target is missing",
  ambiguous_dependency_target: "a dependency target is ambiguous",
  finding_location_mismatch: "a finding location does not match the graph",
  unreachable_affected: "an affected package is unreachable from a root",
  alternative_path_limit: "the alternative path limit was reached; some paths may be omitted",
  input_incomplete: "input data was incomplete; coverage is limited",
  input_limit: "an input limit was reached; coverage is limited",
};

function statusBadge(status) {
  const label = COVERAGE_STATUS_LABELS[status] || "Unknown";
  return el("span", `badge badge-${status || "unknown"}`, label);
}

function skipReasonLabel(reason) {
  return SKIP_REASON_LABELS[reason] || `skip reason ${reason || "not recorded"}`;
}

function providerErrorText(error) {
  if (!error || typeof error !== "object") {
    return String(error || "unknown provider error");
  }
  const kind = error.kind || "error";
  const detail = error.detail ?? error.retry_after_seconds;
  switch (kind) {
    case "rate_limited":
      return `provider rate limited${detail !== undefined ? ` (retry after ${detail}s)` : ""}`;
    case "timeout":
      return "provider timed out";
    case "malformed":
      return "provider response was malformed";
    case "response_too_large":
      return "provider response exceeded its byte limit";
    case "unavailable":
      return "provider unavailable";
    case "not_found":
      return "advisory record not found";
    case "budget":
      return "provider request budget exhausted";
    case "redirect":
      return "provider redirected the request";
    default:
      return `${kind}${detail !== undefined ? `: ${String(detail)}` : ""}`;
  }
}

function problemText(problem) {
  if (!problem || typeof problem !== "object") {
    return String(problem || "unknown problem");
  }
  const kind = problem.kind || "problem";
  const detail = problem.detail;
  switch (kind) {
    case "query":
      return `provider query failed: ${providerErrorText(detail)}`;
    case "record":
      return `advisory record ${detail && detail.id ? detail.id : "unknown"} failed: ${providerErrorText(detail && detail.error)}`;
    case "revision_mismatch":
      return `revision mismatch for ${detail}`;
    case "unevaluable_record":
      return `unevaluable advisory record ${detail}`;
    case "alias_disagreement":
      return `alias disagreement for ${detail}`;
    case "evaluation_limit":
      return "evaluation limit reached";
    default:
      return `${kind}${detail !== undefined ? `: ${String(detail)}` : ""}`;
  }
}

function graphIssueText(issue) {
  const name = String(issue || "unknown_issue");
  const explanation = GRAPH_ISSUE_EXPLANATIONS[name] || "graph coverage may be incomplete";
  return `${name} — ${explanation}`;
}

function identityText(identity) {
  if (!identity || (!identity.name && !identity.version)) {
    return "Unavailable";
  }
  return `${identity.name || "unknown package"}${identity.version ? `@${identity.version}` : ""}`;
}

function queryText(query) {
  return query && query.ecosystem && query.name
    ? `${query.ecosystem}:${query.name}@${query.version || "unknown"}`
    : null;
}

function coverageEntry(coverage) {
  const skipped = coverage.status === "skipped";
  const packageIdentity = skipped
    ? (coverage.package || {})
    : (coverage.package || coverage.query || {});
  const query = coverage.query || {};
  const packageText = identityText(packageIdentity);
  const actualQuery = queryText(query);
  const displayPackage = skipped
    ? packageText
    : coverage.package
      ? packageText
      : actualQuery
        ? `${packageText} (from query)`
        : "Unavailable";
  const displayQuery = skipped ? "Not sent" : actualQuery || "Not recorded";
  const locations = (coverage.locations || []).map(
    (location) => `${location.lockfile} · ${location.package_id}`,
  );
  const withdrawn = (coverage.withdrawn || []).map(
    (advisory) => `${advisory.id} (modified ${advisory.modified || "unknown"})`,
  );
  const problems = (coverage.problems || []).map(problemText);
  const findings = coverage.findings || [];
  return el("div", "coverage-entry", undefined, [
    el("div", "coverage-head", undefined, [
      el("strong", null, packageText),
      statusBadge(coverage.status),
    ]),
    meta([
      ["Package", displayPackage],
      ["Ecosystem", packageIdentity.ecosystem || query.ecosystem || "not recorded", packageIdentity.ecosystem || query.ecosystem ? null : "meta-muted"],
      ["Query", displayQuery, skipped ? "meta-muted" : actualQuery ? null : "meta-muted"],
      ["Skip reason", coverage.skip_reason ? skipReasonLabel(coverage.skip_reason) : "Not applicable", coverage.skip_reason ? "meta-warn" : "meta-muted"],
      ["Problems", problems.length > 0 ? list(problems) : "None", problems.length > 0 ? "meta-warn" : "meta-muted"],
      ["Withdrawn advisories", withdrawn.length > 0 ? list(withdrawn) : "None", withdrawn.length > 0 ? null : "meta-muted"],
      ["Affected locations", locations.length > 0 ? list(locations) : "Not recorded", locations.length > 0 ? null : "meta-muted"],
      ["Findings", findings.length > 0 ? String(findings.length) : "None", findings.length > 0 ? null : "meta-muted"],
    ]),
  ]);
}

function renderAdvisoryCoverage(report) {
  const intelligence = report.intelligence;
  if (!intelligence || intelligence.status !== "available" || !intelligence.result) {
    const unavailable = panelWide(
      "Advisory coverage",
      el(
        "p",
        "banner-note",
        "Advisory intelligence was unavailable. Coverage is not evaluated, and zero findings must not be read as a clean result.",
      ),
    );
    unavailable.id = "advisory-coverage";
    return unavailable;
  }
  const packages = intelligence.result.packages || [];
  const counts = { queried: 0, skipped: 0, incomplete: 0, failed: 0 };
  for (const coverage of packages) {
    counts[coverage.status] = (counts[coverage.status] || 0) + 1;
  }
  const gaps = packages.length - counts.queried;
  const summary =
    `${packages.length} coverage entr${packages.length === 1 ? "y" : "ies"}: ` +
    `${counts.queried} queried, ${counts.skipped} skipped, ${counts.incomplete} incomplete, ${counts.failed} failed.` +
    (gaps > 0 ? ` ${gaps} gap${gaps === 1 ? "" : "s"} require review.` : " All entries were queried.");
  const content =
    packages.length > 0
      ? el("div", "coverage-entries", undefined, packages.map((coverage) => coverageEntry(coverage)))
      : el("p", "muted", "No advisory coverage entries were recorded.");
  const section = panelWide("Advisory coverage", el("p", "coverage-summary", summary), content);
  section.id = "advisory-coverage";
  return section;
}

function renderCoverage(report) {
  const intelligence = report.intelligence;
  const coverage = el("div", "grid report-coverage");
  coverage.append(renderAdvisoryCoverage(report));

  const lockfileRows = (report.lockfiles || []).map((lock) => {
    const parsed = lock.parsed || {};
    const issues = (parsed.issues || []).map(issueLabel);
    const cell = (label, className, text, children) => {
      const td = el("td", className, text, children);
      td.setAttribute("data-label", label);
      return td;
    };
    return el("tr", undefined, undefined, [
      cell("Lockfile / blob", "lockfile-cell", undefined, [
        el("code", null, lock.path || "unrecorded"),
        el("div", "small muted hash", `blob ${lock.blob || "unrecorded"}`),
      ]),
      cell("Parse status", null, parsed.status || "unknown"),
      cell("Packages", null, String((parsed.packages || []).length)),
      cell("Issues", issues.length > 0 ? null : "meta-muted", undefined, [issues.length > 0 ? list(issues) : "None"]),
    ]);
  });

  if (lockfileRows.length > 0) {
    const lockfileTable = el("div", "table-scroll");
    lockfileTable.setAttribute("tabindex", "0");
    lockfileTable.setAttribute("role", "region");
    lockfileTable.setAttribute("aria-label", "Retained lockfiles and parse coverage");
    const table = el("table", "lockfile-table");
    const caption = el("caption", null, "Retained lockfiles and parse coverage");
    const thead = el("thead");
    const headRow = el("tr");
    for (const label of ["Lockfile / blob", "Parse status", "Packages", "Issues"]) {
      headRow.append(el("th", undefined, label));
    }
    thead.append(headRow);
    const tbody = el("tbody");
    for (const row of lockfileRows) {
      tbody.append(row);
    }
    table.append(caption, thead, tbody);
    lockfileTable.append(table);
    coverage.append(panelWide(`Lockfiles (${lockfileRows.length})`, lockfileTable));
  } else {
    coverage.append(panelWide("Lockfiles (0)", el("p", "muted", "No lockfiles retained.")));
  }

  if (intelligence && intelligence.status === "available") {
    const result = intelligence.result || {};
    coverage.append(
      panel(
        "Intelligence",
        meta([
          ["Provider", result.provider || "unknown"],
          ["Snapshot", intelligence.snapshot || "not recorded"],
          ["Snapshot provenance", intelligence.snapshot_provenance || "not recorded"],
          ["Input incomplete", result.input_incomplete ? "yes" : "no"],
          ["Evidence SHA-256", el("code", "hash", intelligence.evidence_sha256 || "not recorded")],
        ]),
      ),
    );
  } else {
    coverage.append(
      panel(
        "Intelligence",
        el(
          "p",
          "banner-note",
          "Advisory intelligence was unavailable. This is not a clean scan and no conclusion about vulnerabilities can be drawn.",
        ),
        meta([
          ["Snapshot provenance", intelligence && intelligence.snapshot_provenance || "not recorded"],
        ]),
      ),
    );
  }

  const graphIssues = (report.graph && report.graph.issues) || [];
  const graphPanel = panel(
    "Graph and paths",
    meta([
      ["Graph complete", report.graph && report.graph.complete ? "yes" : "no"],
      ["Graph issues", String(graphIssues.length)],
      ["Paths", String(((report.graph && report.graph.paths) || []).length)],
    ]),
    graphIssues.length > 0
      ? list(graphIssues.map(graphIssueText))
      : el("p", "muted", "None recorded."),
    el(
      "p",
      "small muted",
      "Paths describe declared dependency relationships. Runtime activation remains unknown.",
    ),
  );
  graphPanel.id = "graph-paths";
  coverage.append(graphPanel);

  coverage.append(
    panel(
      "Ingestion issues",
      report.ingestion && report.ingestion.issues && report.ingestion.issues.length > 0
        ? list(report.ingestion.issues.map(issueLabel))
        : el("p", "muted", "None recorded."),
      report.ingestion && report.ingestion.omitted_issues > 0
        ? el("p", "small muted", `${report.ingestion.omitted_issues} ingestion issue(s) omitted by the report limit.`)
        : el("p", "small muted", "No ingestion issues were omitted."),
    ),
  );

  return coverage;
}

function issueLabel(issue) {
  if (!issue) {
    return "unrecorded issue";
  }
  const subject = issue.subject ? ` · ${issue.subject}` : "";
  const path = issue.path ? ` (${issue.path})` : "";
  return `${issue.kind || "issue"}${subject}${path}`;
}

function advisoryCoverageGaps(report) {
  const intelligence = report.intelligence;
  if (!intelligence || intelligence.status !== "available" || !intelligence.result) {
    return 0;
  }
  return (intelligence.result.packages || []).filter(
    (coverage) => coverage.status !== "queried",
  ).length;
}

function reportIsClean(report) {
  const intelligence = report.intelligence;
  if (!intelligence || intelligence.status !== "available" || !intelligence.result) {
    return false;
  }
  const gaps = (intelligence.result.packages || []).filter(
    (coverage) => coverage.status !== "queried",
  ).length;
  return (
    report.status === "complete" &&
    gaps === 0 &&
    Boolean(report.graph && report.graph.complete)
  );
}

function renderNoFindings(report, clean) {
  if (clean) {
    return panelWide(
      "No matching advisories",
      el(
        "p",
        null,
        "No matching advisory records were returned for the configured intelligence and supported in-scope inputs at this revision.",
      ),
      el(
        "p",
        "small muted",
        "This claim is limited to configured data and supported inputs. Runtime reachability is unknown and heuristics are not evaluated.",
      ),
    );
  }
  return panelWide("No findings recorded");
}

function findingSummary(findings) {
  if (findings.length === 0) {
    return "0 findings";
  }
  let malware = 0;
  let vuln = 0;
  for (const entry of findings) {
    if (entry.finding && entry.finding.category === "published_malware") {
      malware += 1;
    } else {
      vuln += 1;
    }
  }
  const parts = [];
  if (malware > 0) {
    parts.push(`${malware} published malware`);
  }
  if (vuln > 0) {
    parts.push(`${vuln} vulnerabilit${vuln === 1 ? "y" : "ies"}`);
  }
  return `${findings.length} finding${findings.length === 1 ? "" : "s"} (${parts.join(", ")})`;
}

function coverageAnchor(label) {
  const link = el("a", "banner-link", label || "See coverage details.");
  link.setAttribute("href", "#advisory-coverage");
  return link;
}

function graphAnchor(label) {
  const link = el("a", "banner-link", label || "See graph and paths.");
  link.setAttribute("href", "#graph-paths");
  return link;
}

function reportContext(report) {
  const ingestion = report.ingestion || {};
  const repository = ingestion.repository || "";
  const commit = ingestion.commit || "";
  const repositoryText = repository
    ? repository.startsWith("https://github.com/")
      ? repository.slice("https://github.com/".length)
      : repository
    : "Repository unavailable";
  const context = el("p", "report-context", undefined, [
    el("span", null, repositoryText),
    document.createTextNode(" · "),
  ]);
  const commitSpan = el("span");
  if (commit) {
    commitSpan.append(document.createTextNode("Commit "));
    commitSpan.append(el("code", null, commit.slice(0, 12)));
  } else {
    commitSpan.textContent = "Commit unavailable";
  }
  context.append(commitSpan);
  return context;
}

function bannerDetails(report, findings, intelligence, gaps, clean) {
  if (clean) {
    return null;
  }
  const available = intelligence && intelligence.status === "available" && intelligence.result;
  let coverageLabel;
  if (!available) {
    coverageLabel = "Advisory intelligence unavailable";
  } else if (gaps > 0) {
    coverageLabel = `${gaps} advisory coverage gap${gaps === 1 ? "" : "s"}`;
  } else {
    coverageLabel = "See advisory coverage";
  }
  const children = [];
  if (report.status === "partial") {
    children.push("Partial — incomplete coverage. ");
  } else if (report.status === "unsupported") {
    children.push("No supported lockfile input was processed. Absence of findings is not a clean result. ");
  } else if (report.status === "failed") {
    children.push("The scan failed or coverage cannot be trusted. No clean conclusion is available. ");
  } else if (!available) {
    children.push("Advisory intelligence was unavailable. No clean conclusion is available. ");
  } else {
    children.push("The report is not clean: coverage gaps or graph limitations were detected. ");
  }
  children.push(coverageAnchor(coverageLabel));
  const graphComplete = report.graph && report.graph.complete;
  if (!report.graph || !graphComplete || report.status === "complete") {
    children.push(document.createTextNode(" "));
    children.push(graphAnchor("See graph and paths"));
  }
  return el("p", null, undefined, children);
}

function renderReport(report) {
  reportRoot.replaceChildren();
  const state = STATES[report.status] || STATES.failed;
  const banner = el("div", `banner ${state.tone}`);
  const findings = collectFindings(report);
  const intelligence = report.intelligence;
  const gaps = advisoryCoverageGaps(report);
  const clean = reportIsClean(report);

  reportRoot.append(reportContext(report));
  reportRoot.append(banner);
  banner.append(el("p", "banner-label", `${state.label} · ${findingSummary(findings)}`));

  const details = bannerDetails(report, findings, intelligence, gaps, clean);
  if (details) {
    banner.append(details);
  }
  if (!clean && findings.length === 0) {
    banner.append(
      el(
        "p",
        "banner-note",
        "Vulnerability status remains uncertain because coverage is incomplete.",
      ),
    );
  }

  const stack = el("div", "report-stack");
  const commit = report.ingestion && report.ingestion.commit;
  const tree = report.ingestion && report.ingestion.tree;
  const summarySection = panelWide(
    "What was scanned",
    meta([
      ["Repository", report.ingestion && report.ingestion.repository || "not recorded"],
      ["Commit", commit ? el("code", "hash", commit) : "not recorded"],
      ["Ingestion", `${report.ingestion && report.ingestion.status || "unknown"} · tree ${tree ? tree.slice(0, 12) : "not recorded"}`],
      [
        "Explicit unknowns",
        `Heuristics: ${report.heuristics === "not_evaluated" ? "not evaluated" : String(report.heuristics || "not evaluated")} · ` +
        `Severity: ${report.severity || "unknown"} · ` +
        `Confidence: ${report.confidence || "unknown"} · ` +
        `Runtime reachability: ${report.runtime_reachability || "unknown"}`,
      ],
    ]),
    el(
      "p",
      "small muted",
      `Report status: ${report.status || "unknown"} · Scanner version: ${report.scanner_version || "unknown"}` +
      (tree ? ` · Tree ${tree}` : ""),
    ),
  );
  summarySection.classList.add("panel-summary");
  if (findings.length > 0) {
    const findingGrid = el("div", "findings");
    for (const entry of findings) {
      findingGrid.append(renderFinding(report.graph, entry.finding));
    }
    stack.append(
      panelWide(
        `Findings (${findings.length})`,
        findingGrid,
      ),
    );
  } else {
    stack.append(renderNoFindings(report, clean));
  }

  stack.append(summarySection);
  stack.append(renderCoverage(report));
  reportRoot.append(stack);

  results.hidden = false;
  resultsTitle.focus();
}

function collectFindings(report) {
  const intelligence = report.intelligence;
  if (!intelligence || intelligence.status !== "available" || !intelligence.result) {
    return [];
  }
  const entries = [];
  for (const coverage of intelligence.result.packages || []) {
    const query = coverage.query || {};
    for (const finding of coverage.findings || []) {
      entries.push({
        finding: {
          ...finding,
          query,
          locations: coverage.locations || [],
        },
      });
    }
  }
  return entries;
}

form.addEventListener("submit", (event) => {
  event.preventDefault();
  results.hidden = true;
  const { repository, commit, valid } = validate();
  if (!valid) {
    return;
  }
  runScan({
    repository,
    ...(commit ? { commit } : {}),
  });
});