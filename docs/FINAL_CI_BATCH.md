# Final source CI and optional container verification batch

This is the source CI batch to run on a clean Ubuntu checkout. It is not a
claim that the final image has been built, that remote CI has passed, or that
container distribution is ready. The container job is separately executable
but remains blocked by the image legal/source-delivery items in
`docs/IMAGE_RELEASE.md`.

## Ubuntu source gates

```bash
./scripts/prepare_vendor.sh
python3 scripts/gen_third_party_notices.py --vendor container/vendor --out THIRD_PARTY_NOTICES.md --license-dir container/licenses/third-party
cargo fmt --all -- --check
cargo clippy --locked --offline --workspace --all-targets --all-features -- -D warnings
cargo test --locked --offline --workspace --all-features
cargo test --locked --offline -p nightjar-scanner --no-default-features
python3 scripts/check_doc_links.py --self-test
python3 scripts/check_doc_links.py
python3 scripts/ui_regression.py
git diff --check          # only inside a Git worktree; ci.sh skips otherwise
python3 scripts/m03_successor_verify.py
```

Expected: strict license generation passes 219 crates/0 gaps/406 files;
formatting, Clippy, tests, doc links, UI regression, and the M03 successor
verifier pass. Outside a Git worktree, `ci.sh` explicitly skips
`git diff --check` instead of failing. `ci.sh` is the source CI entry point and
now runs the strict license generation and M03 checks before builds; frozen and
container checks remain opt-in. Full `ci.sh` was not rerun after this change
per the no-repeated-local-CI boundary; its syntax, workflow pin assertions,
doc links, and strict command were verified.

## Frozen external differentials (only with acquired corpora)

```bash
RUN_FROZEN_DIFFERENCES=1 \
NIGHTJAR_M02_CORPUS=/path/to/m02-m04 \
NIGHTJAR_M03_CORPUS="$PWD/crates/nightjar-scanner/tests/fixtures/m03-successor" \
NIGHTJAR_M05_CORPUS=/path/to/m05 \
OSV_SCANNER=/path/to/osv-scanner_2.7.1_linux_amd64 \
./scripts/ci.sh
```

`scripts/verify_m02_m04_corpus.py` and `scripts/verify_m05_corpus.py` must pass
before the ignored tests. The M05 verifier reruns OSV-Scanner, requires complete
canonical JSON equality, and supports `--self-test` for negative cases. Missing
corpora or OSV exit `2` with SKIP; a frozen run treats nonzero as failure. M02/M04
expected 2/2 and 1/1; M05 expected 1/1. The bundled `m03-successor`
fixture is the default M03 source check; an external `NIGHTJAR_M03_CORPUS` is
optional for a fully external frozen batch. Acquisition recipes and hashes are
in `docs/PUBLIC_DIFFERENTIALS.md`; public CI must not use private `/tmp`
corpora.

## Container batch (blocked by image legal/source-delivery requirements)

```bash
./scripts/container_build.sh nightjar-service:ci
./scripts/deployment_smoke.sh --image nightjar-service:ci
./scripts/shutdown_smoke.sh --image nightjar-service:ci
```

`container_build.sh` uses Docker Buildx only, shared vendored preparation, a
locked `cargo metadata`, and strict license generation. Strict generation now
passes with 219 crates and 0 gaps, including r-efi AUTHORS/MIT evidence. The
container batch remains blocked by the image-release items in
`docs/IMAGE_RELEASE.md`: full CA/glibc/GCC/Rust runtime texts and
corresponding-source delivery. Resolve those owner/legal items, or explicitly
approve a documented exception, before running this batch. No final container
rebuild has been performed for this candidate.
