# Nightjar

**Find what hides in your dependencies.**

Nightjar is an open-source, self-hosted dependency security scanner for public GitHub repositories. It identifies known vulnerabilities and published malicious-package records in Rust and npm dependencies, tracing findings to the exact commit, lockfile occurrence, affected version, and advisory evidence.

Built with Rust. No accounts, databases, paid APIs, or AI dependencies.

## Features

- **Commit-pinned scanning** — analyze a repository at an immutable Git commit.
- **Vulnerability detection** — match dependency versions against known security advisories.
- **Malware intelligence** — identify published malicious-package records with affected-version evidence.
- **Dependency paths** — trace affected packages through their dependency relationships.
- **Evidence-backed reports** — inspect advisory references, package occurrences, and recorded fixed versions.
- **Transparent coverage** — distinguish complete, partial, unsupported, and failed analyses.
- **Self-hosted web interface** — a lightweight triage console with dark and light themes.
- **Offline parsing** — use the Rust scanner library without network transport.

## Supported ecosystems

| **Ecosystem** | **Lockfile** | **Supported versions** |
| :-: | :-: | :-: |
| Rust / Cargo | `Cargo.lock` | v3, v4 |
| JavaScript / npm | `package-lock.json` | v2, v3 |

Nightjar currently supports public GitHub repositories. Private repositories and additional package ecosystems are outside the current scope.

## Screenshots

![Nightjar landing page with synthetic placeholder data](docs/screenshots/landing.png)

![Nightjar findings report with synthetic findings](docs/screenshots/findings.png)

Both screenshots are production React captures using synthetic example data. The findings report uses the illustrative repository `example/coverage` and a `aaaaaaaaaa` commit; package names, advisory IDs and paths are illustrative. No real repository, advisory or user data is shown.

## Quickstart

### Run from source

Requires Rust `1.100.1`, Node `24.24.0`, and npm `11.21.3` for the build.

```sh
npm --prefix frontend ci --ignore-scripts --no-audit --no-fund
npm --prefix frontend run build
cargo run --locked -p nightjar-service
```

Open [http://127.0.0.1:3000](http://127.0.0.1:3000/) in your browser.

Enter a public GitHub repository URL and start a scan. Optionally provide a full 40-character commit SHA to analyze a specific revision.

### Build a local container

Docker with Buildx is required.

```sh
./scripts/container_build.sh nightjar-service:v1.0.0
```

Run the container with restricted privileges and host-loopback publication:

```sh
docker run --rm \
  --read-only \
  --tmpfs /tmp:rw,noexec,nosuid,size=64m \
  --cap-drop=ALL \
  --security-opt no-new-privileges \
  -p 127.0.0.1:3000:3000 \
  --env NIGHTJAR_BIND_ADDR=0.0.0.0:3000 \
  --env NIGHTJAR_PUBLIC_SCAN_STARTS_PER_HOUR=3 \
  nightjar-service:v1.0.0
```

The hourly admission budget is a conservative example, not a guaranteed sustainable provider quota.
The image embeds frontend assets in the Rust binary. Node and npm are used only in the build stage.

This source publication does not include a prebuilt container image or a hosted service.

See [Self-hosting](SELF_HOSTING.md) for deployment, reverse proxy configuration, and rollback instructions.

## How it works

1. Resolve the repository to an immutable Git commit.
2. Retrieve supported lockfiles and relevant manifest evidence.
3. Parse dependencies and construct occurrence-level dependency graphs.
4. Match supported package coordinates against vulnerability and malware metadata.
5. Assemble a bounded report containing findings, affected paths, evidence, and coverage information.

Nightjar never executes, builds, or installs scanned repository code.

## Understanding results

A finding establishes that an affected dependency occurrence matches published advisory evidence. It does not establish runtime exploitability or application-level reachability.

| **Report status** | **Meaning** |
| :-: | :-: |
| Complete | Configured analysis completed within its supported scope. |
| Partial | Some coverage is incomplete. Additional findings may exist. |
| Unsupported | The supplied dependency format or input is not supported. |
| Failed | The requested analysis could not be completed. |

**Zero findings does not mean a repository is secure.** Results are limited to supported inputs, available intelligence, and completed checks.

Recorded fixed versions come from advisory metadata. Nightjar does not verify upgrades or patches.

## Architecture

Nightjar uses a modular Rust scanner library and an Axum HTTP service.

```
Public GitHub repository

          |
          v
Commit-pinned ingestion
          |
          v
Lockfile parsing and identity validation
          |
          v
Advisory matching and dependency graphs
          |
          v
Evidence and coverage report
          |
          v
Web triage console
```

The scanner library supports network-free parsing, bounded dependency graph traversal, advisory matching, and report assembly. The web interface is a React 19 + TypeScript single-page application built with Vite and Tailwind CSS; its production assets are embedded in the Rust/Axum binary.

See the [architecture documentation](docs/ARCHITECTURE.md) for implementation details.

## Configuration

| **Environment variable** | **Default** | **Description** |
| :-: | --- | --- |
| `NIGHTJAR_BIND_ADDR` | `127.0.0.1:3000` | HTTP service bind address. |
| `NIGHTJAR_PUBLIC_SCAN_STARTS_PER_HOUR` | Unset | Optional process-local hourly scan admission budget. |

The container binds internally to `0.0.0.0:3000`. Publish its backend port only on host loopback when using the documented reverse proxy topology.

### Resource limits

| **Resource** | **Limit** |
| --- | --- |
| Request body | 8 KiB |
| Concurrent application scans | 4 |
| Cooperative scan deadline | 35 seconds |
| Dependency occurrences | 25,000 |
| Serialized report | 32 MiB |

Public deployments require additional ingress protection, TLS, resource controls, and provider quota management.

## Security and limitations

- Known vulnerability and published-malware detection only.
- Heuristic malware detection is not evaluated.
- No runtime exploitability or reachability analysis.
- No execution of scanned repository code.
- No retrieval of malicious package payloads.
- Incomplete advisory coverage is disclosed explicitly.
- Upstream provider availability and rate limits can affect results.
- The verified container runtime targets Linux x86_64.

See [Detection methodology](docs/DETECTION_METHODOLOGY.md) and [Security policy](SECURITY.md) for additional details.

## Development and testing

Run the standard repository checks:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
python3 scripts/check_doc_links.py
```

Prepare vendored dependencies for offline builds:

```sh
./scripts/prepare_vendor.sh
```

The initial preparation requires network access or a populated Cargo registry.

See the [architecture documentation](docs/ARCHITECTURE.md) and [supported inputs](docs/PRODUCT_SPEC.md) for more detail.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md) for development guidelines.

Report security vulnerabilities according to [SECURITY.md](SECURITY.md). Do not disclose sensitive vulnerabilities through public issues.

## License

Nightjar is licensed under the [Apache License 2.0](LICENSE).

Copyright (c) 2026 Faizan Farrukh. See [NOTICE](NOTICE) for the copyright notice.

Third-party components and their attribution records are documented in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

## Manual accessibility check

Run the service from source and open `http://127.0.0.1:3000/`.

Before relying on the interface, verify:

- Keyboard-only navigation reaches every control, with visible focus and no traps.
- Headings, landmarks, form labels, errors, and status messages are announced correctly.
- Text contrast meets WCAG AA, and 200% zoom plus 320px reflow do not lose content or controls.
- Screen-reader users receive results, coverage gaps, and errors in a predictable order.
- `prefers-reduced-motion` is respected and touch targets are adequate.

Record the browser, assistive technology, and date with the check result.
