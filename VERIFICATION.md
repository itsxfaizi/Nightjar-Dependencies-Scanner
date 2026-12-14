# Verification summary

This file describes the v1.0.0 source publication candidate only. Local Git
was initialized in the isolated public candidate with an initial commit; no
remote push, tag, remote CI, rebuild, or deployment has been performed.

## Final source verification (public candidate)

- 513-file manifest: `sha256sum -c` OK. Clean isolated checkout: 513 files,
  0 unmanifested, 0 missing; manifest remained OK after execution.
- Source checks PASS: `cargo fmt --all -- --check`; Clippy
  `--offline --locked --workspace --all-targets --all-features -- -D warnings`;
  workspace tests; scanner `--no-default-features`; documentation links
  (21 files, 0 errors); UI regression; CI pin assertions; strict license
  generation (219 crates, 0 gaps, 406 files); M03 successor verifier and
  baseline test (1/1).
- Frozen differentials 5/5: M02 2/2; M04 1/1; M05 valid, two-directory,
  self-test 5/5 negatives, and ignored test 1/1. External corpora and OSV
  2.7.1 are required; these are not part of the default offline suite and
  public CI must not use private `/tmp` corpora.
- Dependency audit: OSV-Scanner 2.7.1 scanned `Cargo.lock` (221 packages) with
  0 issues. `cargo-audit` and `cargo-deny` are not installed and no existing
  enforceable source security gate was established.
- Private repository HEAD `1838326` is clean. No application, frontend,
  scanner, runtime, or dependency changes were made.
- README includes two sanitized actual Nightjar screenshots; the findings
  screenshot is explicitly labeled synthetic. OCR privacy checks found no
  personal-path text in either image.
- The 513-file source archive and SHA-256 are recorded outside the publication
  tree; the current checksum is in `nightjar-v1.0.0-verification-evidence.txt`
  beside the publication.

## Source CI versus container verification

Source CI (the `gates` job and `scripts/ci.sh`) prepares vendored crates, runs
strict license generation, formatting, Clippy, workspace tests, the
no-default scanner test, release build, shutdown smoke, documentation links,
UI regression, and M03 verification. Frozen and container checks are opt-in.
M03 is a default source check; strict license generation is now a default
source check. Full `ci.sh` was not rerun after adding the strict step per the
no-repeated-local-CI boundary; its syntax, workflow pin assertions, doc links,
and strict command were verified.

The `container` job is separately executable: `container_build.sh` plus
deployment/shutdown smoke tests. It remains distinct from source CI. Image
publication is BLOCKED/DEFERRED by `docs/IMAGE_RELEASE.md` pending full CA/
glibc/GCC/Rust runtime license texts and corresponding-source delivery. No
final container rebuild or image redistribution is claimed.

## Frozen differential opt-in

```bash
RUN_FROZEN_DIFFERENCES=1 \
NIGHTJAR_M02_CORPUS=/path/to/m02-m04 \
NIGHTJAR_M03_CORPUS=/path/to/m03 \
NIGHTJAR_M05_CORPUS=/path/to/m05 \
OSV_SCANNER=/path/to/osv-scanner_2.7.1_linux_amd64 \
./scripts/ci.sh
```

`scripts/verify_m02_m04_corpus.py` and `scripts/verify_m05_corpus.py` must pass
before the ignored tests. Expected results are M02 2/2, M04 1/1, and M05 1/1;
M05 also supports `--self-test` for negative cases. The bundled `m03-successor`
fixture is the default M03 source check; an external `NIGHTJAR_M03_CORPUS` is
optional for a fully external frozen batch. Acquisition recipes and hashes are
in `docs/PUBLIC_DIFFERENTIALS.md`; missing corpora or OSV exit `2` with SKIP,
and a frozen run treats nonzero as failure. Public CI must not use private
`/tmp` corpora.

## Not verified / deferred

- Remote GitHub Actions execution.
- Manual accessibility/live-announcement testing (checklist is in the release
  evidence).
- Production TLS/ingress and production abuse configuration.
- Load, resource, and concurrency measurements.
- Image build/smoke and container distribution; image publication remains
  blocked/deferred.
- `cargo-audit`/`cargo-deny` installation (not available; OSV-Scanner was used).
- Hosted service publication.

## Candidate-specific scope

`scripts/ci.sh` now runs strict license generation and documents M03 as part of
source CI; `.github/workflows/ci.yml` comments preserve the separate container
job and opt-in frozen/container behavior. `VERIFICATION.md`, `README.md`, and
`docs/FINAL_CI_BATCH.md` were synchronized with these results. r-efi 7.2.0
uses its exact upstream AUTHORS file as MIT licensing evidence; no LICENSE was
fabricated. No application, frontend, scanner, runtime, or dependency changes
were made.