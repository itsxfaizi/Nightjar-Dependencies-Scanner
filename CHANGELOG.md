# Changelog

All notable user-facing changes to this self-hosted project are recorded here.
This candidate is **not a released version**; no tag or publication has been
made.

## Unreleased / v1.0.0 candidate

### Added

- Rust scanner library for Cargo and npm lockfile parsing, advisory/malware
  matching, bounded dependency graphs, and report assembly.
- Axum service with public GitHub repository/commit ingestion and a static
  dependency-free triage console.
- Explicit coverage states: complete, partial, unsupported, and failed, including
  skipped, incomplete, withdrawn, and failed entries.
- Container image based on pinned builder/runtime digests, non-root, read-only
  friendly, with graceful shutdown.
### Third-party license bundle and deterministic notice generation.

### Publication preparation

- Default CI runs the M03 successor verifier; M02/M04/M05 remain opt-in with
  hash-verified corpus recipes and explicit skip messages.
- Nested license/attribution files, recovered upstream license/attribution
  files with SHA-256 provenance, and a strict missing-license gate.
- Docker/Buildx-only container builds, pinned frontend digest, specific
  `.dockerignore` allowlist, and `/container/vendor/` + `/.cargo/config.toml`
  ignores.
- Strict license generation currently exits `2` on `r-efi 7.2.0` (upstream
  `AUTHORS` only), pending owner/legal resolution.

### Detection scope

- Known advisories and published malware records from OSV-compatible metadata.
- No heuristic detection, runtime exploitability inference, or reachability
  claims.
- Fixed versions are advisory-recorded, not tested patches.

### Limits

- x86_64/linux runtime only.
- No hosted service, accounts, history, queues, paid intelligence, or AI
  requirements.
- Coverage can be partial, unsupported, or failed; skipped entries were not
  queried.
- GitHub private vulnerability reporting is not enabled yet.

### Verification status

Local implementation and frozen-candidate verification passed under the private
R03/R04 records. Remote GitHub Actions, production TLS/ingress validation, manual
accessibility, and publication approval remain outstanding. See
`VERIFICATION.md` for the split between verified and unverified items.

## Older releases

No prior public releases exist.
