# Quality gates

## Fixtures and correctness

Before each implementation milestone, freeze the fixture cases and expected outputs independently from the code. Keep development and held-out cases separate by repository or closely related case family and pin the evaluation manifest before tuning. Prefer hand-authored synthetic input and vetted inert upstream lockfile excerpts with preserved terms. Use public package and advisory metadata without downloading payloads.

| Cases | Required gate |
| --- | --- |
| npm aliases, nested and duplicate versions, workspaces, optional packages, alternative registry and unknown origin | Exact occurrence identities and graph edges, or an explicit limitation |
| Cargo workspaces, duplicate versions, optional and platform dependencies, path and Git packages | Exact supported identities and paths. Distinguish unavailable workspace context |
| OSV introduced/fixed/last affected/limit, enumerated versions, prereleases, unsupported ranges, withdrawals, duplicates and aliases | Exact affected and unaffected boundaries, groups and record provenance |
| Known malware metadata, incomplete version bounds, shared feeds, heuristics | Exact claims for reviewed matches and explicit limits for ambiguous records |
| Missing, malformed, truncated, unauthenticated rate limit and oversize inputs, resource caps | Expected state and stable diagnostic, no false assurance |
| Repeated scans over a pinned input tuple | Byte-identical normalized reports excluding timestamps and durations |

For each heuristic, require a held-out corpus with at least 30 labeled positive and 100 labeled negative cases, precision ≥95%, recall ≥50%, F1 ≥0.65 and false-positive rate ≤1%. Report counts, rates, labeling basis, sample sizes and limitations. Undefined metrics or insufficient data keep the heuristic disabled. Gates protect the evaluation corpus and do not estimate population accuracy.

Compare pinned fixtures and frozen feeds with OSV-Scanner and Cargo Audit on overlapping support. Record findings present in each tool and resolve disagreements from original package and advisory evidence. Shared feeds count once. For each tool, count the proportion of ground-truth findings traceable to the exact commit, lockfile occurrence, version, advisory record and dependency path where derivable. Publish component completeness as well as the joint rate.

## Runtime and tool gates

Once a scanner exists, record fixture sizes and counts, host/tool versions, p50/p95 latency, throughput and peak RSS for cold and warm runs on small, medium and capped fixtures. Keep local compute and upstream timing separate. Report repeat counts and caps. Measure a baseline before setting regression budgets.

Run Rust format, Clippy and tests on the workspace once it exists. Add Wiremock if M01 HTTP failures benefit from controlled timing and responses. Consider Proptest for normalization and version invariants, cargo-fuzz for bounded parser inputs, Criterion for repeatable hot-path regressions, cargo-audit for RustSec advisory checks, and cargo-deny when enforceable source/license policy is established. Adopt at the relevant milestone based on a gap in current checks.

## Harness gate

Run the link checker and its self-test, parse Codex TOML with Python 3.11 or later, validate five skill frontmatters, and verify Codex discovers the skills and role names in a fresh read-only run. Reconstruct milestone, evidence and next action without prior conversation. Check policy and canonical doc ownership. Capture exposed usage and label inaccessible metrics.

## Retrieval benchmark

Run these prompts with scoped search and exact source verification.

1. Which upstream object proves the immutable scan target, and what limits apply to blob reads?
2. How is an OSV fixed boundary interpreted, and when may aliases collapse?
3. What is the held-out heuristic gate and what does a shared feed count as?

After representative Rust and TypeScript source exists, retain these documentation controls and add paired code tasks covering cross-module calls, affected paths and ownership. Use fresh chats, the same corpus fingerprint, model, effort, and prompts, with equivalent verified answers and citations. Compare search-only with graph-assisted search. Count indexing, refresh and rework costs, tool calls, wall time, peak RSS, retrieved bytes and reported model tokens, including cache and reasoning when exposed. Record unknown metrics. Sample at least one edge per supported language and edge class encountered. Exercise missing graph, edited source and index refresh. Enable Graphify only when correctness and coverage hold and total measured cost improves over search.

[Knowledge index](INDEX.md)

## Graph gate

Freeze occurrence, relationship and root expectations before graph code. Compare direct endpoints with controlled Cargo metadata and npm Arborist. Test cycles, diamonds, duplicate coordinates, unresolved selectors, roots from manifests, disconnected affected nodes and exact advisory locations. Verify shortest paths contain only retained edges and remain deterministic under equivalent input reordering. Force graph, work, depth and path limits with synthetic data and require visible coverage issues.
