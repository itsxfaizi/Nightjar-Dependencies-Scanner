#!/usr/bin/env bash
# M09 deployment smoke: serve the release binary or image on localhost and
# check the UI/assets, security headers, JSON/content-type handling, invalid
# input and the externally visible 8 KiB body cap. No external network access.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MODE="host"
IMAGE="${IMAGE:-nightjar-service:r04}"
CONTAINER_CMD="${CONTAINER_CMD:-docker}"
PORT="${PORT:-}"
if [[ "${1:-}" == "--image" ]]; then
  MODE="image"
  shift
fi
if (( $# > 0 )); then
  IMAGE="$1"
fi

if [[ -z "$PORT" ]]; then
  PORT="$(python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
)"
fi

TMP="$(mktemp -d)"
PID=""
CONTAINER=""
cleanup() {
  if [[ -n "$CONTAINER" ]]; then
    if [[ "$("$CONTAINER_CMD" inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null || echo false)" == "true" ]]; then
      echo "WARN: leaving container $CONTAINER running after a failed smoke check" >&2
    else
      "$CONTAINER_CMD" rm "$CONTAINER" >/dev/null 2>&1 || true
    fi
  fi
  if [[ -n "$PID" ]]; then
    kill "$PID" 2>/dev/null || true
    for _ in $(seq 1 50); do
      kill -0 "$PID" 2>/dev/null || break
      sleep 0.1
    done
    if kill -0 "$PID" 2>/dev/null; then
      echo "WARN: leaving host pid $PID running after a failed smoke check" >&2
    else
      wait "$PID" 2>/dev/null || true
    fi
  fi
  rm -rf "$TMP"
}
trap cleanup EXIT

FAILED=0
check() {
  local name="$1" expected="$2" url="$3"
  shift 3
  local code
  if ! code="$(curl -sS --max-time 5 -D "$TMP/headers" -o "$TMP/body" "$@" -w '%{http_code}' "$url")"; then
    echo "FAIL $name: request failed"
    FAILED=1
    return 0
  fi
  if [[ "$code" != "$expected" ]]; then
    echo "FAIL $name: expected $expected got $code"
    FAILED=1
    return 0
  fi
  echo "ok $name ($code)"
}

check_body() {
  local name="$1" pattern="$2"
  if grep -q -- "$pattern" "$TMP/body"; then
    echo "ok $name"
  else
    echo "FAIL $name: body missing $pattern"
    FAILED=1
  fi
}

check_header() {
  local name="$1" pattern="$2"
  if grep -qi -- "$pattern" "$TMP/headers"; then
    echo "ok $name"
  else
    echo "FAIL $name: header missing $pattern"
    FAILED=1
  fi
}

start_service() {
  if [[ "$MODE" == "image" ]]; then
    if ! command -v "$CONTAINER_CMD" >/dev/null 2>&1; then
      echo "ERROR: $CONTAINER_CMD not available" >&2
      return 1
    fi
    CONTAINER="nightjar-smoke-$$"
    if ! "$CONTAINER_CMD" run -d --name "$CONTAINER" \
      --cap-drop=ALL --security-opt no-new-privileges --read-only \
      -p "127.0.0.1:$PORT:3000" "$IMAGE" >"$TMP/container-id"; then
      echo "ERROR: container failed to start" >&2
      return 1
    fi
  else
    if [[ ! -x "$ROOT/target/release/nightjar-service" ]]; then
      echo "ERROR: build target/release/nightjar-service first" >&2
      return 1
    fi
    NIGHTJAR_BIND_ADDR="127.0.0.1:$PORT" "$ROOT/target/release/nightjar-service" >"$TMP/service.log" 2>&1 &
    PID=$!
  fi

  local i
  for i in $(seq 1 100); do
    if curl -fsS --max-time 1 "http://127.0.0.1:$PORT/" >/dev/null 2>&1; then
      return 0
    fi
    if [[ "$MODE" == "image" ]]; then
      if ! "$CONTAINER_CMD" inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null | grep -q true; then
        echo "ERROR: container exited" >&2
        "$CONTAINER_CMD" logs "$CONTAINER" 2>&1 | tail -40 || true
        return 1
      fi
    else
      if ! kill -0 "$PID" 2>/dev/null; then
        echo "ERROR: service exited" >&2
        cat "$TMP/service.log" >&2 || true
        return 1
      fi
    fi
    sleep 0.1
  done
  echo "ERROR: service did not become ready" >&2
  return 1
}

stop_and_check() {
  local start_ns end_ns exit_code i running rc
  start_ns=$(date +%s%N)
  if [[ "$MODE" == "image" ]]; then
    if ! "$CONTAINER_CMD" kill -s TERM "$CONTAINER" >/dev/null; then
      echo "FAIL graceful stop: container kill failed"
      FAILED=1
      return
    fi
    for i in $(seq 1 100); do
      running="$("$CONTAINER_CMD" inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null || echo false)"
      [[ "$running" != "true" ]] && break
      sleep 0.1
    done
    if [[ "$running" == "true" ]]; then
      echo "FAIL graceful stop: container still running after 10s"
      FAILED=1
      return
    fi
    exit_code="$("$CONTAINER_CMD" inspect -f '{{.State.ExitCode}}' "$CONTAINER" 2>/dev/null || echo 1)"
  else
    kill -TERM "$PID" 2>/dev/null || true
    for i in $(seq 1 100); do
      kill -0 "$PID" 2>/dev/null || break
      sleep 0.1
    done
    if kill -0 "$PID" 2>/dev/null; then
      echo "FAIL graceful stop: host still running after 10s"
      FAILED=1
      return
    fi
    rc=0
    wait "$PID" 2>/dev/null || rc=$?
    exit_code=$rc
  fi
  end_ns=$(date +%s%N)
  if [[ "$exit_code" != "0" ]]; then
    echo "FAIL graceful stop: exit $exit_code"
    FAILED=1
    return
  fi
  if (( end_ns - start_ns > 10000000000 )); then
    echo "FAIL graceful stop: took >10s"
    FAILED=1
    return
  fi
  echo "ok graceful stop (exit 0, $(( (end_ns - start_ns) / 1000000 ))ms)"
}

start_service || exit 1
API="http://127.0.0.1:$PORT"

check "ui" 200 "$API/"
check_header "ui csp" "default-src 'self'"
check_header "ui nosniff" "x-content-type-options: nosniff"
check_header "ui referrer" "referrer-policy: no-referrer"
check_header "ui no-store" '^cache-control: no-store'
check_body "ui mount" 'id="root"'
mapfile -t FRONTEND_ASSETS < <(grep -oE '/assets/[A-Za-z0-9_-]+[.](js|css|png)' "$TMP/body" | sort -u)
if (( ${#FRONTEND_ASSETS[@]} != 3 )); then
  echo "FAIL expected three hashed frontend assets"
  FAILED=1
fi
for uri in "${FRONTEND_ASSETS[@]}"; do
  check "hashed asset $uri" 200 "$API$uri"
  check_header "asset immutable cache" '^cache-control: public, max-age=31536000, immutable'
  check_header "asset nosniff" '^x-content-type-options: nosniff'
  case "$uri" in
    *.js)
      check_header "JavaScript MIME" '^content-type: text/javascript'
      check_body "scan client" '/api/scan'
      ;;
    *.css) check_header "CSS MIME" '^content-type: text/css' ;;
    *.png) check_header "PNG MIME" '^content-type: image/png' ;;
  esac
done
check "frontend redistribution notices" 200 "$API/licenses/frontend"
check_header "notices MIME" '^content-type: text/plain'
check_body "React license" 'react-dom'
check_body "Tailwind license" 'Tailwind Labs'
check_body "Rolldown license" "VoidZero Inc."
check "unknown asset" 404 "$API/assets/unknown.js"
check "raw traversal" 404 "$API/assets/../index.html" --path-as-is
check "encoded traversal" 404 "$API/assets/%2e%2e%2findex.html" --path-as-is
check "private build manifest" 404 "$API/.vite/nightjar-assets.json"

check "invalid json" 400 "$API/api/scan" \
  -X POST -H 'Content-Type: application/json' --data-binary 'not json'
check_body "invalid json error" '"error"'

check "invalid repository" 400 "$API/api/scan" \
  -X POST -H 'Content-Type: application/json' \
  --data-binary '{"repository":"https://example.com/a/b"}'
check_body "invalid repository error" '"error"'

check "invalid commit" 400 "$API/api/scan" \
  -X POST -H 'Content-Type: application/json' \
  --data-binary '{"repository":"https://github.com/a/b","commit":"not-a-sha"}'
check_body "invalid commit error" '"error"'

check "wrong content type" 415 "$API/api/scan" \
  -X POST -H 'Content-Type: text/plain' \
  --data-binary '{"repository":"https://github.com/a/b"}'
check_body "wrong content type error" '"error"'

python3 - "$TMP/oversize.json" <<'PY'
import sys
pad = "x" * 9000
with open(sys.argv[1], "w") as f:
    f.write('{"repository":"https://github.com/a/b","padding":"' + pad + '"}')
PY
check "oversized body" 413 "$API/api/scan" \
  -X POST -H 'Content-Type: application/json' \
  --data-binary "@$TMP/oversize.json"
check_body "oversized body error" '"error"'

python3 - "$TMP/boundary8192.json" "$TMP/boundary8193.json" <<'PY'
import sys
for path, length in ((sys.argv[1], 8192), (sys.argv[2], 8193)):
    prefix = '{"padding":"'
    suffix = '"'
    pad = "x" * (length - len(prefix) - len(suffix))
    assert length - len(prefix) - len(suffix) >= 0
    with open(path, "w") as f:
        f.write(prefix + pad + suffix)
PY
check "body limit boundary 8192" 400 "$API/api/scan" \
  -X POST -H 'Content-Type: application/json' \
  --data-binary "@$TMP/boundary8192.json"
check_body "body limit boundary 8192 error" '"error"'
check "body limit boundary 8193" 413 "$API/api/scan" \
  -X POST -H 'Content-Type: application/json' \
  --data-binary "@$TMP/boundary8193.json"
check_body "body limit boundary 8193 error" '"error"'

stop_and_check

if [[ "$FAILED" -eq 0 ]]; then
  echo "PASS $MODE release"
  exit 0
fi
echo "SMOKE_FAILED" >&2
exit 1