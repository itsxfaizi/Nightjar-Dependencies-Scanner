#!/usr/bin/env bash
# Exercise the normal production binary and replay deterministic report fixtures.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY="${NIGHTJAR_SERVICE_BINARY:-$ROOT/target/release/nightjar-service}"
PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1]); s.close()')"
ORIGIN="http://127.0.0.1:$PORT"
NIGHTJAR_BIND_ADDR="127.0.0.1:$PORT" "$BINARY" &
pid=$!
cleanup() {
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
}
trap cleanup EXIT
for _ in {1..100}; do
  if curl -fsS --max-time 1 "$ORIGIN/" -o /dev/null 2>/dev/null; then
    break
  fi
  kill -0 "$pid"
  sleep 0.1
done
curl -fsS --max-time 1 "$ORIGIN/" -o /dev/null
cd "$ROOT/frontend"
NIGHTJAR_AXUM_ORIGIN="$ORIGIN" node tests/browser.mjs
kill -TERM "$pid"
wait "$pid"
trap - EXIT
