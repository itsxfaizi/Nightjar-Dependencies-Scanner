# Nightjar frontend foundation

This development preview uses the Nocturnal Precision color, typography, spacing and focus styles from the approved baseline. The header uses the supplied mask artwork, cropped and resized to a local PNG. The supplied interface board guides later visual work. Its sample findings, scan steps, severity, and confidence labels do not define scanner capabilities.

The existing Rust service still serves the vanilla scanner. The React preview contains the brand, scan form, and complete report view. Axum still serves the original UI. Static asset integration is a separate milestone.

## Build and test

Use Node 24.24.0 and npm 11.21.3. Chrome or Chromium and Python 3 are required for the production browser tests. Set `NIGHTJAR_CHROME` to use a different Chromium executable and `NIGHTJAR_SCREENSHOTS` to save review captures.

```sh
npm ci --ignore-scripts --no-audit --no-fund
npm run lint
npm run typecheck
npm run build
npm test
```

Run `npm run dev` from this directory. Vite binds to loopback and forwards the exact `/api/scan` URL to Axum on `127.0.0.1:3000`. Run the existing service on that address to exercise the proxy.

Vite emits `dist/index.html` and hashed same-origin assets below `dist/assets/`. The built page uses external JS, CSS and PNG files. The browser smoke serves these files with the exact Axum CSP and checks that React mounts and the local logo and Tailwind are present. Axum integration will embed an allowlisted set of files with their correct MIME types. The current Rust binary is the fallback throughout this milestone.

## Dependencies and notices

| Dependency | Purpose | Package license |
| --- | --- | --- |
| React, React DOM | Render the browser UI | MIT |
| TypeScript, React types | Strict type checking and JSX types | Apache-2.0 (TypeScript), MIT (types) |
| Vite, React plugin | Static bundling and development server | MIT |
| Tailwind, Tailwind Vite plugin | Compile utilities without Preflight | MIT |
| Biome | TypeScript and JSX lint | MIT OR Apache-2.0 |

Vite emits the original notices for React 19.3.1, React DOM 19.3.1, and Scheduler 0.28.0 in `dist/.vite/license.md`. Keep those notices and [Tailwind's package license](licenses/tailwindcss-MIT.txt) with any distribution of the built assets. Confirm the supplied artwork's redistribution terms before public release.

Initial lock review on 2026-12-14 covered 113 lock entries. Each has license metadata. The 107 independently fetched entries use the npm registry and SHA-512 integrity. The remaining six are bundled inside the integrity-pinned optional Oxide WASM archive. The lock marks one package with an install script (macOS-only fsevents). Project npm configuration disables lifecycle scripts during install. `npm audit --json` returned zero known findings for the full lock on the audit date.

[React TypeScript](https://react.dev/learn/typescript) · [Vite build options](https://vite.dev/config/build-options) · [Vite proxy](https://vite.dev/config/server-options#server-proxy) · [Tailwind Preflight](https://tailwindcss.com/docs/preflight#disabling-preflight) · [npm ci](https://docs.npmjs.com/cli/v11/commands/npm-ci/)

## Baseline verification

Against public baseline `a48df38`, a clean install with an empty npm cache reproduced all five generated files and left the lockfile byte-identical. Lint, strict type check, production CSP smoke, and the original UI regression passed. The Vite proxy returned the same HTTP 400, JSON error, and CSP as a direct request to the existing Axum service using an invalid repository URL.

## Scan form verification

The scan form mirrors Axum's repository and commit rules after UI trimming, rejects URL queries, fragments and clone suffixes before sending, and submits a same-origin JSON request. The API client checks the v1 envelope and the nested fields used in the report. Payloads that the UI does not read stay opaque.

The browser waits up to 36 seconds. Cancel ends the browser wait. It does not promise that Axum stopped work. No scan is automatically retried. A valid Retry-After value on HTTP 429 or 503 is displayed, bounded to 300 seconds. A cancelled or superseded response cannot replace the current state.

`npm test` covers validator and decoder units, HTTP integration with real loopback responses, and the built React page under the unchanged CSP. It checks errors 400/422/429/502/503/504, timeout during body read, connection loss, malformed JSON, request abortion, duplicate submit protection, and error recovery. Chromium checks keyboard operation and focus, horizontal overflow at 390 CSS px, and the light and dark logo treatment. The live check through Vite and unchanged Axum returned a partial v1 report at ripgrep commit `3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f`. Six invalid inputs were rejected by both frontend validation and Axum.

## Report rendering verification

The report preserves status and coverage independently. A zero-finding report only says “No matching advisories” with complete report, ingestion and graph coverage, available intelligence, and no advisory gaps. A skipped entry shows its own package identity and “Not sent”. Paths are associated with an advisory and its exact affected occurrence, including when two package versions share an advisory ID.

`npm test` replays the original UI fixture and exercises every report status, both zero-finding cases, advisory evidence, missing fix versions, withdrawn advisories, graph limits, and hostile strings under the original CSP. Keyboard tests cover fragment targets, disclosure, and pager focus. Screenshots were reviewed at 1440 × 960 and 390 × 844 in dark and light. A live scan on unchanged Axum decoded 85 coverage entries at the pinned ripgrep commit.

The headless Chrome 159 production build was measured over three local runs with an 11,482,110-byte fixture, 25,000 coverage entries and graph nodes, 256 findings, and 128 paths. The interval from starting the local response to the second animation frame was 253–307 ms. Observed long tasks were 55–65 ms in these runs. The initial report mounted 460 elements, including 20 finding cards and zero detailed coverage entries. Opening coverage mounted 20 entries at a time. Paging took 23–31 ms for findings and opening coverage took 32–71 ms. Native disclosure and 20-item pages kept the DOM bounded without a virtualization dependency.
