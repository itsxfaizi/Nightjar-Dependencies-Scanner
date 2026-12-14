# Source-release acceptance

**Status:** READY FOR SOURCE REVIEW. This candidate is a source-only release
candidate. It does not require, and is not blocked by, prebuilt container
publication.

This document covers the source workspace and its licensing/differential
evidence. Binary image acceptance is separate in `IMAGE_RELEASE.md`.

## Artifact

- Public workspace: candidate root (`.`)
- Manifest: `nightjar-public-manifest.sha256` beside the candidate
- Differential report: `nightjar-public-diff-report.txt` beside the candidate
- Private repository HEAD: `1838326`, unchanged and clean
- Local Git initialization/initial commit in the isolated public candidate only; no remote push, tag, image publication or deployment

## Acceptance matrix

| Item | Evidence | Result |
| --- | --- | --- |
| Application source integrity | `crates/*/src`, `Cargo.toml`, `Cargo.lock` byte-identical to private HEAD `1838326`; no scanner/API/frontend/dependency logic changes | PASS |
| Build hygiene | `cargo fmt --all -- --check`, shell/Python syntax, staged license assets, `/container/vendor/` and `/.cargo/config.toml` ignores, Buildx-only scripts/Dockerfile, pinned frontend digest | PASS |
| License generator | Strict generation exits 0 with 219 crates, 0 gaps, 406 license/evidence files; r-efi 7.2.0 uses exact upstream AUTHORS as MIT evidence with no fabricated LICENSE; nested paths and AUTHORS evidence retained; staging/sentinel/byte-identical/missing-notice regressions pass | PASS |
| M03 successor | `scripts/m03_successor_verify.py` passes by default; historical M03 bytes are unavailable and are not replaced | PASS (successor); historical M03 unavailable |
| M02/M04 reproducibility | `scripts/reproduce_m02_m04.sh` from an empty directory; npm metadata `8219e64f...`; input lock `c45641cf...`; M02 2/2 and M04 1/1 pass | PASS |
| M05 reproducibility | OSV-Scanner v2.7.1 actual offline execution; path-independent canonicalization of only `results[].source.path`; raw comparator hash preserved; complete canonical JSON equality; MAL member/lock/executable hashes; negative tests reject invalid lockfile, modified metadata, modified non-path comparator field, hand-written comparator, wrong executable; two-directory test and Nightjar M05 1/1 | PASS |
| Privacy | Manifest rescan of all 513 public files plus archive members: zero personal paths, private agent records or secrets | PASS |
| Documentation links | All local Markdown links and self-test pass | PASS |
| Manifest/differential report | Manifest verifies; report records identical/changed/missing/added counts and zero application-logic diffs | PASS |

## Source-only exclusions

The following are image/binary-distribution items and do not block this
source-only candidate:

- prebuilt image digest and rebuild attestation
- actual runtime package inventory and full CA/glibc/GCC license texts
- glibc written offer/corresponding-source delivery
- GCC Runtime Library Exception delivery for distributed runtime libraries
- remote CI, manual accessibility, production TLS and tag/artifact publication

A source-only release must still carry the third-party crate notices and the
r-efi AUTHORS evidence included here. It must not claim that a prebuilt image
has been published or that image legal/source-delivery requirements are met.

## Next

Owner review of this source candidate. Any publication step requires a new
manifest/diff refresh and the image-release gate in `IMAGE_RELEASE.md`.
