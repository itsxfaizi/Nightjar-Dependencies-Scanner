#!/usr/bin/env bash
# M09 repeatable offline gates: format, Clippy, workspace/transport tests,
# release build, strict license generation, M03 verification, doc links,
# browser regression, diff check, optional frozen differentials and optional
# container build/smoke.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [[ ! -d container/vendor || ! -f .cargo/config.toml ]]; then
  ./scripts/prepare_vendor.sh
fi

export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
export IMAGE="${IMAGE:-nightjar-service:r04}"

run() {
  printf '\n== %s ==\n' "$*"
  "$@"
}

# Source CI: strict license bundle must pass before any build or smoke test.
run python3 scripts/gen_third_party_notices.py --vendor container/vendor --out THIRD_PARTY_NOTICES.md --license-dir container/licenses/third-party

npm_offline=()
if [[ "${NIGHTJAR_NPM_OFFLINE:-0}" == "1" ]]; then
  npm_offline+=(--offline)
fi
run npm --prefix frontend ci --ignore-scripts --no-audit --no-fund "${npm_offline[@]}"
run npm --prefix frontend run lint
run npm --prefix frontend run typecheck
run npm --prefix frontend run build
run node --test frontend/tests/*.test.mjs

run cargo fmt --all -- --check
run cargo clippy --offline --locked --workspace --all-targets --all-features -- -D warnings
run cargo test --offline --locked --workspace --all-features
run cargo test --offline --locked -p nightjar-scanner --no-default-features
run cargo build --offline --locked --release -p nightjar-service
run scripts/frontend_service_smoke.sh
run scripts/shutdown_smoke.sh
run python3 scripts/check_doc_links.py --self-test
run python3 scripts/check_doc_links.py
run python3 scripts/ui_regression.py
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  run git diff --check
else
  echo "SKIP git diff --check (not a Git worktree)"
fi
run python3 scripts/m03_successor_verify.py

if [[ "${RUN_FROZEN_DIFFERENCES:-0}" == "1" ]]; then
  : "${NIGHTJAR_M02_CORPUS:?set NIGHTJAR_M02_CORPUS to the frozen M02 corpus}"
  : "${NIGHTJAR_M03_CORPUS:?set NIGHTJAR_M03_CORPUS to the frozen M03 corpus}"
  : "${NIGHTJAR_M05_CORPUS:?set NIGHTJAR_M05_CORPUS to the frozen M05 corpus}"
  run python3 scripts/verify_m02_m04_corpus.py
  run python3 scripts/verify_m05_corpus.py \
    --osv "${OSV_SCANNER:?set OSV_SCANNER to the pinned OSV-Scanner v2.7.1 binary}"
  run cargo test --offline --locked --workspace --all-features --test m02_differential -- --ignored controlled_metadata_agrees pinned_public_inventory_agrees_with_raw_records
  run cargo test --offline --locked --workspace --all-features --test m04_differential -- --ignored controlled_graph_edges_agree
  run python3 scripts/m03_successor_verify.py
  run cargo test --offline --locked --workspace --all-features --test m03_successor_baseline
  run cargo test --offline --locked --workspace --all-features --test m05 -- --ignored same_record_agrees_with_offline_osv_scanner
else
  echo "SKIP M02/M04 external metadata differentials (not executed)"
  echo "SKIP M05 offline comparator (not executed)"
  echo "Set RUN_FROZEN_DIFFERENCES=1 and the three corpus env vars to run them."
fi

if [[ "${RUN_CONTAINER_SMOKE:-0}" == "1" ]]; then
  run scripts/deployment_smoke.sh
  run scripts/container_build.sh "$IMAGE"
  run scripts/shutdown_smoke.sh --image "$IMAGE"
  run scripts/deployment_smoke.sh --image "$IMAGE"
else
  echo "SKIP container build/smoke (set RUN_CONTAINER_SMOKE=1)"
fi