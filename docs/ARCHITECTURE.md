# Architecture

The modular monolith uses stable Rust, Axum, Tokio, Serde and Reqwest. The scanner library defines reusable repository inputs and offers GitHub ingestion behind its default-enabled `github` feature. Without this feature, the library has no HTTP dependencies. The report pipeline consumes those inputs, derives advisory coverage and a bounded dependency graph, and is exposed through the same library and the Axum service. Build a React/TypeScript/Vite/Tailwind UI in M07 and serve the compiled assets from Axum. [Stack decision](decisions/ADR-0001-MVP.md)

## M01 GitHub ingestion

1. Validate a canonical HTTPS GitHub repository URL with exactly owner and repo, no credentials, explicit port, query or fragment. Validate owner/repo segments and the optional full hex SHA. Build all network locations from typed components and fixed service endpoints. Disable redirects. Treat a moved repository as a request to supply the current URL.
2. Use repository metadata to check public visibility. For default-branch scans, resolve the exact heads ref once and validate the echoed ref and commit object type. Fetch the Git commit by that ID or by the supplied SHA, verify its echoed ID and capture its tree SHA. Git object endpoints avoid downloading commit diffs. Never follow URL fields from responses.
3. Request one recursive tree by validated tree SHA. Inspect regular blobs by path and mode. A truncated tree can still supply usable entries, but cannot establish complete coverage. Process the visible entries deterministically and report truncation. Sort candidate paths bytewise before applying file and byte limits.
4. Select exact basenames Cargo.lock and package-lock.json and, where needed, colocated Cargo.toml or package.json from the same tree. M01 leaves workspace discovery to the later manifest-aware pipeline. Treat paths as labels and never materialize repository files on disk. Exclude generated dependency paths, symlinks, submodules and unsupported metadata inputs. Reject ambiguous or traversal-like paths. Retrieve each blob by tree-listed ID and verify its Git object hash over the decoded bytes. Never chase URLs or filesystem references inside files.
5. Hand immutable bytes and commit/tree/blob/path identities to the scanner. Keep skip reasons and aggregate limits visible even if earlier files succeed.

### Initial limits and outcomes

| Control | Initial bound |
| --- | --- |
| API attempts | 12 total per scan, including retries |
| Requests and scans in flight | 1 per scan, 4 scans per process without queuing |
| Time | 3 s connect, 5 s per request, 20 s total |
| Tree | 8 MiB response and at most 50,000 entries considered for file selection |
| Input blobs | At most 8 unique blobs, 2 MiB decoded each, 8 MiB decoded in aggregate |
| Encoded blob response | 3 MiB streamed cap, plus enforce decoded caps |
| Repository, reference and commit metadata | 256 KiB per response |
| Diagnostics | First 64 issues with omitted count |

Allow at most one retry per request for a transient transport error or upstream 5xx within the budgets. Treat GitHub rate exhaustion as a typed failure or partial result with bounded retry information. Do not retry in-request on a rate limit. Fail if the repository or immutable tree cannot be established. A truncated tree, oversize or unverified blob, or exhausted budget yields partial if any supported input was retained and failed otherwise. A fully enumerated tree containing only unsupported lockfile entries yields unsupported. If a supported lockfile is retained alongside an unsupported entry, return partial and explain each gap. An input-free tree is unsupported. These limits are engineering starting points for M01 measurement.

Use streaming byte limits regardless of Content-Length. Disable proxies in the outbound client, require HTTPS, and pin GitHub API version 2026-03-10. Bounded retry hints use at most 300 seconds. Disallow response compression or independently cap decoded responses. Validate response shape and stable typed error mapping. Return no secrets or untrusted response bodies to callers. [GitHub Git refs](https://docs.github.com/en/rest/git/refs#get-a-reference) · [GitHub Git commits](https://docs.github.com/en/rest/git/commits#get-a-commit) · [GitHub API evidence](research/SOURCES.md#github-rest-ingestion) · [Threat model](THREAT_MODEL.md)

## M02 lockfile parsing

The library's `parse_lockfile` entry point accepts ecosystem, bytes and optional caller-scoped manifests from the same snapshot. Its per-lockfile report includes format version, status, package occurrences, direct relationship data, manifest context and bounded coverage issues. Cargo lock identities use name, version and source. npm identities preserve installation locations, including workspace links and aliases. The API exposes no network or filesystem input mechanism. The Axum endpoint remains an ingestion endpoint.

Enforce 2 MiB per file, 8 MiB combined input, at most eight manifests, 25,000 package records, 100,000 relationship records and 64 reported diagnostics with an omitted count. An over-limit package table yields an explicit partial report without an arbitrary package prefix. Use the TOML and JSON parsers' nesting limits. Reject duplicate keys and ambiguous recognized identities. Retain raw origin and selector values in parsing memory when required for disambiguation. Serialized URL evidence omits URL credentials and query data, and retains recognized pinned Git fragments.

## M03 advisory matching

`Matcher` accepts parsed lockfiles and a trusted public npm allowlist through a framework-independent `IntelligenceProvider`. The optional `osv` adapter sends only eligible ecosystem, name and version plus provider-generated pagination cursors. Detail requests use validated advisory IDs. The caller corroborates the public npm coordinate and registry configuration outside the scanned repository. A known Cargo public registry source is eligible. Registry documentation in the lockfile describes declared provenance. It cannot establish the runtime environment.

The provider resolves per-query cursors and retrieves full records by ID. Compare each record's exact normalized modification time to its hit reference and fingerprint the original JSON with SHA-256. Reports join findings to every lockfile occurrence in their coverage group. A cache retains successful query results and exact advisory revisions for up to five minutes at scan start. It stores up to 512 query keys and 64 records totaling at most 8 MiB of original record bytes. Incomplete query pages and failed records are not cached. Expired data requires a fresh response.

| Budget | Bound |
| --- | --- |
| Input | 64 lockfiles, 25,000 occurrences and 8 MiB occurrence labels |
| Queries | 256 distinct eligible coordinates, 32 per batch, four pages per batch |
| Full records | 128 candidate references per coordinate, 64 detail calls and 16 MiB of newly retrieved record bytes |
| Response | 1 MiB per exchange, 1 KiB pagination cursor |
| Time and retries | 25-second scan deadline, five seconds per OSV call including at most one transient retry |
| Evaluation | 64 MiB weighted record evaluations including fix checks, up to 32 fix candidates per alias group |

OSV calls go to fixed HTTPS without proxies, redirects or compression. Rate limits halt further network work in the current scan. Completed results remain eligible for evaluation. Coverage reports skips and incomplete or failed results independently of confirmed matches. The Axum route remains at the ingestion boundary.

[Knowledge index](INDEX.md)

## M04 dependency graph

The graph consumes parsed lockfiles and the advisory report through the scanner library. It preserves occurrences and direct relationship evidence, attaches findings to exact occurrences, and derives bounded shortest paths. Parser targets determine adjacency. Missing targets remain unresolved relationships. Workspace and root evidence determine starting nodes.

Use native ordered indexes and adjacency lists as recorded in [ADR 0003](decisions/ADR-0003-GRAPH.md). A reported path describes declared dependency relationships. Runtime activation remains unknown. Graph coverage and path truncation are reported explicitly.

## M05 malware metadata

The M03 provider and registry eligibility boundary also carries OSV `MAL-` records. An explicit MAL ID or alias classifies a matched finding as `published_malware`; unrelated vulnerability records remain separate. Match only supported affected package versions, preserve record IDs, aliases, modification time and byte hash, and retain every exact lockfile occurrence. A withdrawn or unevaluable record does not become an active match. Incomplete provider or version evaluation remains incomplete coverage. A MAL range endpoint is not a verified remediation claim; malware findings have no `fixed_versions`. Category does not imply severity, independent confirmation, runtime reachability or confidence in the publisher's allegation.

Heuristic detection is deferred and reported as not evaluated. No runtime heuristic is enabled until a reviewed held-out corpus meets the [gate](QUALITY_GATES.md#fixtures-and-correctness); reactivation requires a candidate that separates case families and passes every heuristic gate.

## M06 reports

The scanner library `report::assemble` combines immutable ingestion, parsed lockfiles, advisory coverage and a derived dependency graph. It reparses retained bytes with the selected retained manifest inputs and validates occurrence and registry eligibility joins. The intelligence result and its snapshot label are caller supplied; the label is not an independently verified snapshot. Reports explicitly mark heuristics not evaluated and severity, confidence and runtime reachability unknown. Evidence and verified vulnerability fix candidates remain in the underlying advisory records. Missing intelligence and incomplete graph, parsing or advisory coverage remain visible.

The builder limits retained files and lockfiles to 64, occurrences to 25,000, manifests per lockfile to eight, and `to_json` output to 32 MiB. Limits return typed errors. `Report` does not implement Serde serialization; the public JSON path enforces the limit while writing. An evidence SHA-256 covers the canonicalized caller-supplied advisory result, not the provider's entire snapshot. Caller-supplied advisory evidence remains trusted. M07 adds a scan endpoint and triage console over this library.

## M07 web UI

`nightjar-service` exposes `POST /api/scan` with the same 8 KiB body limit and error mapping as ingestion. The pipeline ingests a public GitHub repository or pinned commit, parses every supported lockfile with colocated manifests, derives public npm corroboration from `registry.npmjs.org` sources, runs the existing OSV matcher, and assembles a report with `report::assemble`. A 35 second service deadline bounds the combined request. The service remains stateless and synchronous; there is no job queue, history or server-side progress stream.

The web UI is a React 19.3 + TypeScript 7.0 single-page application built with Vite 8 and styled with Tailwind CSS 4. `npm --prefix frontend run build` emits hashed JavaScript, CSS and image assets plus a build manifest; `crates/nightjar-service/build.rs` embeds the built shell and assets through a generated `frontend.rs` (`include!`/`include_bytes!`) only after the build manifest and source/output SHA-256 inventory verify. Axum serves the shell, hashed assets and `/licenses/frontend` under the baseline CSP (`default-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'`), with `nosniff`, `no-referrer`, `no-store` on the HTML and immutable caching on hashed assets. Node/npm are build-time only; the runtime image contains no Node or frontend toolchain. The UI keeps the existing skip link, labeled inputs, described-by errors, polite pending region, alert failure region, result-heading focus management, responsive layouts, dark-mode support and reduced-motion support; rendering uses DOM APIs and text content only. Partial, unsupported and failed reports render explicit non-clean banners; intelligence unavailable has its own warning; a complete zero-finding report is bounded to configured data and supported inputs. `npm test` covers validators, HTTP integration, the built page and browser regression. The report view preserves status, coverage, uncertainty and synthetic/explicit unknown labeling; heuristics remain not evaluated, and severity, confidence and runtime reachability remain unknown.

Scan limits include 64 lockfiles, 25,000 occurrences, eight manifests per lockfile, a 32 MiB report cap and a 35 second request deadline. The scan endpoint (`POST /api/scan`) also holds a process-wide four-scan whole-scan permit across ingestion through report serialization and returns 503 when saturated; `POST /ingest` is ingestion-only and retains the scanner's existing GitHub concurrency semaphore rather than the whole-scan permit. Public npm corroboration is derived from lockfile sources, not an external curation service. The snapshot label `live-unversioned` is service-supplied provenance, not an authenticated provider snapshot. The live network path relies on the existing M01/M03 components and was not exercised under the no-external-network boundary; the pipeline is covered by pinned-fixture tests.
