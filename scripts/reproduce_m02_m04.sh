#!/usr/bin/env bash
# Rebuild the hash-pinned M02/M04 corpus from an empty directory and run the
# ignored differentials. Requires Node v22.20.0, npm, cargo, curl.
#
# Usage: ./scripts/reproduce_m02_m04.sh /path/to/empty-corpus
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CORPUS="${1:?usage: $0 /path/to/empty-corpus}"

if [ -e "$CORPUS" ] && [ -n "$(ls -A "$CORPUS")" ]; then
  echo "CORPUS MUST BE EMPTY: $CORPUS" >&2
  exit 1
fi
mkdir -p "$CORPUS"

NODE_BIN="${NODE_BIN:-node}"
if [ "$("$NODE_BIN" -v)" != "v22.20.0" ]; then
  echo "REQUIRED Node v22.20.0, found $("$NODE_BIN" -v)" >&2
  exit 1
fi

TOOLS="$(mktemp -d "${TMPDIR:-/tmp}/nj-m02-tools.XXXXXX")"
trap 'rm -rf "$TOOLS"' EXIT

npm install --prefix "$TOOLS" --no-audit --no-fund @npmcli/arborist@9.9.4 >/dev/null
cp "$ROOT_DIR/scripts/generate_m02_npm_metadata.mjs" "$TOOLS/generate.mjs"

mkdir -p "$CORPUS/cargo/src" "$CORPUS/cargo/crates/local/src" "$CORPUS/npm/packages/local"
cp "$ROOT_DIR/crates/nightjar-scanner/tests/fixtures/m02/package-lock.json" "$CORPUS/npm/package-lock.json"

cat > "$CORPUS/npm/package.json" <<'EOF'
{
  "name": "m02-fixture",
  "version": "1.0.0",
  "workspaces": ["packages/*"],
  "dependencies": {
    "alias": "npm:@scope/real@^1.0.0",
    "local": "file:packages/local",
    "shared": "^1.0.0",
    "git-pkg": "git+https://example.invalid/git-pkg.git",
    "mirror": "1.0.0"
  },
  "optionalDependencies": {
    "optional-pkg": "1.0.0"
  }
}
EOF
printf '%s\n' '{"name":"local","version":"1.0.0"}' > "$CORPUS/npm/packages/local/package.json"

cat > "$CORPUS/cargo/Cargo.toml" <<'EOF'
[package]
name = "fixture-app"
version.workspace = true
edition = "2024"

[workspace]
members = ["crates/local"]
resolver = "3"

[workspace.package]
version = "0.3.0"

[dependencies]
renamed = { package = "fixture-lib", path = "crates/local" }
EOF
cat > "$CORPUS/cargo/crates/local/Cargo.toml" <<'EOF'
[package]
name = "fixture-lib"
version.workspace = true
edition = "2024"
EOF
printf '%s\n' 'fn main() {}' > "$CORPUS/cargo/src/main.rs"
printf '%s\n' 'pub fn fixture_lib() {}' > "$CORPUS/cargo/crates/local/src/lib.rs"

(
  cd "$CORPUS/cargo"
  cargo generate-lockfile --offline --manifest-path Cargo.toml
  cargo metadata --locked --offline --format-version 1 --manifest-path Cargo.toml > metadata.json
)

"$NODE_BIN" "$TOOLS/generate.mjs" "$CORPUS/npm" "$CORPUS/npm/metadata.json"

cat > "$CORPUS/SHA256SUMS" <<'EOF'
c45641cffc6ea80dd247958a2f8ab0bbee3a074a5f823cefc53915bcbed3ca92  npm/package-lock.json
8219e64f27b088f17b5d1aaf04c21ffc3d8c4a9c7bd03a37903e0b5f7c6ee5a9  npm/metadata.json
EOF
(
  cd "$CORPUS"
  sha256sum -c SHA256SUMS
)

curl -fsSL --max-time 60 \
  https://raw.githubusercontent.com/BurntSushi/ripgrep/3e85c6c148fdce38a99ceeb9d2780dc7b03b4a4f/Cargo.lock \
  -o "$CORPUS/ripgrep.lock"
curl -fsSL --max-time 60 \
  https://raw.githubusercontent.com/npm/cli/6233734922ff4b9877212ced0b611edaf422efed/package-lock.json \
  -o "$CORPUS/npm-public.json"
cat > "$CORPUS/SHA256SUMS.public" <<'EOF'
4216c9689e2f80812a51abde30731dbbf5f36d404fda3945bb50f10973336361  ripgrep.lock
a6939d16fbbfd2705a4885cfccbf509f4853b57876d0dd2399fac52124d1646d  npm-public.json
EOF
(
  cd "$CORPUS"
  sha256sum -c SHA256SUMS.public
)

grep -q '0.3.0' "$CORPUS/cargo/Cargo.toml"
grep -q 'fixture-app' "$CORPUS/cargo/Cargo.toml"
grep -q 'fixture-lib' "$CORPUS/cargo/Cargo.toml"
grep -q 'renamed' "$CORPUS/cargo/Cargo.toml"

cd "$ROOT_DIR"
NIGHTJAR_M02_CORPUS="$CORPUS" cargo test --locked --offline -p nightjar-scanner \
  --no-default-features --test m02_differential -- --ignored --nocapture
NIGHTJAR_M02_CORPUS="$CORPUS" cargo test --locked --offline -p nightjar-scanner \
  --no-default-features --test m04_differential controlled_graph_edges_agree \
  -- --ignored --exact --nocapture

echo "M02/M04 REPRODUCTION PASS"
echo "  npm metadata 8219e64f27b088f17b5d1aaf04c21ffc3d8c4a9c7bd03a37903e0b5f7c6ee5a9"
echo "  M02 2/2; M04 1/1"
