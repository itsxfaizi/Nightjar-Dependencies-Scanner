#!/usr/bin/env bash
# Prepare vendored crates and cargo source replacement for offline builds.
# Requires network or a populated Cargo registry the first time.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [[ ! -d container/vendor ]]; then
  echo "Generating container/vendor from Cargo.lock..."
  cargo vendor --locked container/vendor >/dev/null
fi

mkdir -p .cargo
cat > .cargo/config.toml <<EOF
[source.crates-io]
replace-with = "vendored-sources"

[source.vendored-sources]
directory = "container/vendor"
EOF

echo "Vendor ready: container/vendor"
echo "Cargo source replacement: .cargo/config.toml"
