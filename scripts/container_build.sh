#!/usr/bin/env bash
# Build the R04 production image from pinned Node and Rust builders and distroless
# runtime, using the lockfile-derived vendored crates under container/vendor.
# No build-host libraries are copied into the image.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

TAG="${1:-nightjar-service:r04}"
CONTAINER_CMD="${CONTAINER_CMD:-docker}"
RUST_DIGEST="sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85"
RUNTIME_DIGEST="sha256:c1d567fe26771fdc8e105374fd74518b8c0b0835854e50002155f8bf0c5b3136"
META="${TMPDIR:-/tmp}/nightjar-r04-build-meta.json"

if ! command -v "$CONTAINER_CMD" >/dev/null 2>&1; then
  echo "ERROR: Docker is required (Buildx); Podman compatibility is out of scope" >&2
  exit 1
fi
if ! "$CONTAINER_CMD" buildx version >/dev/null 2>&1; then
  echo "ERROR: Docker Buildx is required" >&2
  exit 1
fi

if [[ ! -s LICENSE ]]; then
  echo "ERROR: tracked root LICENSE is missing or empty" >&2
  exit 1
fi

if [[ ! -d container/vendor || ! -f .cargo/config.toml ]]; then
  ./scripts/prepare_vendor.sh
fi
cargo metadata --offline --locked --format-version 1 >/dev/null

mkdir -p container/licenses
cp -f LICENSE container/licenses/LICENSE
python3 scripts/gen_third_party_notices.py \
  --vendor container/vendor \
  --out THIRD_PARTY_NOTICES.md \
  --license-dir container/licenses/third-party

for artifact in THIRD_PARTY_NOTICES.md THIRD_PARTY_NOTICES.csv container/licenses/LICENSE; do
  if [[ ! -s "$artifact" ]]; then
    echo "ERROR: required license artifact is missing or empty: $artifact" >&2
    exit 1
  fi
done
echo "License artifacts:"
sha256sum THIRD_PARTY_NOTICES.md THIRD_PARTY_NOTICES.csv container/licenses/LICENSE
if [[ -z "$(find container/licenses/third-party -type f -print -quit)" ]]; then
  echo "ERROR: vendor license tree is empty: container/licenses/third-party" >&2
  exit 1
fi

NO_CACHE="${NO_CACHE:-0}"
BUILD_ARGS=(
  --build-arg "RUST_IMAGE=rust:1.100.1-bookworm@${RUST_DIGEST}"
  --build-arg "RUNTIME_IMAGE=gcr.io/distroless/cc-debian13:nonroot@${RUNTIME_DIGEST}"
  --load
  --metadata-file "$META"
  -t "$TAG"
  -f Dockerfile
  .
)
if [[ "$NO_CACHE" == "1" ]]; then
  BUILD_ARGS+=(--no-cache)
fi

"$CONTAINER_CMD" buildx build "${BUILD_ARGS[@]}"

DIGEST="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["containerimage.digest"])' "$META")"
SIZE="$("$CONTAINER_CMD" image inspect "$TAG" --format '{{.Size}}')"
ARCH="$("$CONTAINER_CMD" image inspect "$TAG" --format '{{.Architecture}}/{{.Os}}')"
USER="$("$CONTAINER_CMD" image inspect "$TAG" --format '{{.Config.User}}')"
ENTRY="$("$CONTAINER_CMD" image inspect "$TAG" --format '{{json .Config.Entrypoint}}')"
EXPOSED="$("$CONTAINER_CMD" image inspect "$TAG" --format '{{json .Config.ExposedPorts}}')"

cat <<EOF
IMAGE=$TAG
DIGEST=$DIGEST
SIZE_BYTES=$SIZE
ARCH=$ARCH
USER=$USER
ENTRYPOINT=$ENTRY
EXPOSED_PORTS=$EXPOSED
EOF
echo "CONTAINER_IMAGE=$TAG"
echo "CONTAINER_DIGEST=$DIGEST"