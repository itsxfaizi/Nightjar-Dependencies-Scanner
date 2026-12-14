# Nightjar frontend foundation

This development preview uses the Nocturnal Precision color, typography, spacing and focus styles from the approved baseline. The header uses the supplied mask artwork, cropped and resized to a local PNG. The supplied interface board guides later visual work. Its sample findings, scan steps, severity, and confidence labels do not define scanner capabilities.

The existing Rust service still serves the vanilla scanner. The React preview contains the brand and application shell. Scan and report components will be added by feature as they are migrated.

## Build and test

Use Node 24.24.0 and npm 11.21.3. Chrome or Chromium and Python 3 are required for the production browser smoke test.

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
