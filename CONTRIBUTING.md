# Contributing

Contributions are welcome under the project's Apache-2.0 license. By
contributing, you agree that your contributions are licensed as described in
`LICENSE`.

## Before starting

- Open an issue for larger changes to describe the problem and scope.
- Keep changes focused. This candidate freezes scanner, parser, matcher, API,
  frontend, and dependency behavior; licensing, documentation, and publication
  hygiene changes are separate.
- Do not commit private paths, internal corpora, raw report bodies, credentials,
  or agent configuration.

## Development requirements

- Stable Rust and Cargo.
- Python 3.11 or later for documentation checks.
- Network or a populated Cargo registry for `cargo vendor` during image builds.

## Checks

Run the same gates used by CI:

```sh
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
cargo test --locked --workspace --all-features
cargo test --locked -p nightjar-scanner --no-default-features
python3 scripts/check_doc_links.py --self-test
python3 scripts/check_doc_links.py
python3 scripts/ui_regression.py
python3 scripts/m03_successor_verify.py
```

`git diff --check` is a Git-worktree gate; outside a Git worktree it is skipped.
Frozen corpus verifiers run only when their corpora are present:
`python3 scripts/verify_m02_m04_corpus.py` and
`python3 scripts/verify_m05_corpus.py`.

Frozen differential tests are ignored by default. They require externally
acquired corpora and `RUN_FROZEN_DIFFERENCES=1` plus the documented environment
variables. Do not vendor private corpora into the repository.

Container verification (Docker Engine with Buildx; Podman compatibility is out
of scope):

```sh
./scripts/container_build.sh nightjar-service:dev
./scripts/deployment_smoke.sh --image nightjar-service:dev
./scripts/shutdown_smoke.sh --image nightjar-service:dev
```

Strict license generation may exit `2` on `r-efi 7.2.0` (upstream `AUTHORS`
only); see `VERIFICATION.md` and `docs/PUBLIC_DIFFERENTIALS.md` for the owner
blocker.

## Fixture and data rules

- Fixtures must be synthetic, licensed, and self-contained unless upstream
  attribution and a source revision are included.
- Do not add raw report bodies or private evidence. Use hashes and relative
  fixture paths.
- Preserve upstream attribution, source revision, license, and any change notes.
- Do not invent copyright holders, license text, or verification results.

## Documentation

- Update `README.md`, `SECURITY.md`, or `SELF_HOSTING.md` for user-visible changes.
- Do not claim a hosted service, remote CI, manual accessibility, or production TLS
  unless it has actually been verified.
- Keep limitations and incomplete coverage explicit.

## Pull requests

- Include a clear description, verification commands, and results.
- Note any remaining limitation or unverified gate.
- Keep the change set reviewable; separate licensing or publication hygiene from
  behavior changes.
