#!/usr/bin/env bash
# M09 shutdown regression: idle SIGTERM/SIGINT and an active offline request
# stalled at the request-body boundary. The harness sends only SIGTERM/SIGINT
# and fails if the process/container has not exited within the grace period.
# It does not use SIGKILL as part of the shutdown path.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

MODE="host"
IMAGE="${IMAGE:-nightjar-service:r04}"
CONTAINER_CMD="${CONTAINER_CMD:-docker}"
GRACE_SECONDS="${GRACE_SECONDS:-10}"
PORT="${PORT:-}"

if [[ "${1:-}" == "--image" ]]; then
  MODE="image"
  shift
fi
if (( $# > 0 )); then
  IMAGE="$1"
fi

TMP="$(mktemp -d)"
PID=""
CONTAINER=""
cleanup() {
  local status=$?
  if [[ -n "$CONTAINER" ]]; then
    if [[ "$("$CONTAINER_CMD" inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null || echo false)" == "true" ]]; then
      echo "WARN: leaving container $CONTAINER running after a failed shutdown check" >&2
    else
      "$CONTAINER_CMD" rm "$CONTAINER" >/dev/null 2>&1 || true
    fi
  fi
  if [[ -n "$PID" ]] && kill -0 "$PID" 2>/dev/null; then
    kill -TERM "$PID" 2>/dev/null || true
    for _ in $(seq 1 50); do
      kill -0 "$PID" 2>/dev/null || break
      sleep 0.1
    done
    if kill -0 "$PID" 2>/dev/null; then
      echo "WARN: leaving host pid $PID running after a failed shutdown check" >&2
    fi
  fi
  rm -rf "$TMP"
  exit "$status"
}
trap cleanup EXIT

free_port() {
  python3 - <<'PY'
import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])
s.close()
PY
}

start_service() {
  if [[ "$MODE" == "image" ]]; then
    CONTAINER="nightjar-shutdown-$$-$RANDOM"
    if ! "$CONTAINER_CMD" run -d --name "$CONTAINER" \
      --cap-drop=ALL --security-opt no-new-privileges --read-only \
      -p "127.0.0.1:$PORT:3000" "$IMAGE" >"$TMP/container-id" 2>&1; then
      echo "ERROR: container failed to start"
      cat "$TMP/container-id" >&2 || true
      return 1
    fi
  else
    if [[ ! -x "$ROOT/target/release/nightjar-service" ]]; then
      echo "ERROR: build target/release/nightjar-service first" >&2
      return 1
    fi
    NIGHTJAR_BIND_ADDR="127.0.0.1:$PORT" \
      "$ROOT/target/release/nightjar-service" >"$TMP/service.log" 2>&1 &
    PID=$!
  fi

  local i
  for i in $(seq 1 100); do
    if curl -fsS --max-time 1 "http://127.0.0.1:$PORT/" >/dev/null 2>&1; then
      return 0
    fi
    if [[ "$MODE" == "image" ]]; then
      if ! "$CONTAINER_CMD" inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null | grep -q true; then
        echo "ERROR: container exited before ready"
        "$CONTAINER_CMD" logs "$CONTAINER" 2>&1 | tail -40 || true
        return 1
      fi
    else
      if ! kill -0 "$PID" 2>/dev/null; then
        echo "ERROR: service exited before ready"
        cat "$TMP/service.log" >&2 || true
        return 1
      fi
    fi
    sleep 0.05
  done
  echo "ERROR: service did not become ready" >&2
  return 1
}

send_signal() {
  local signal="$1"
  if [[ "$MODE" == "image" ]]; then
    "$CONTAINER_CMD" kill -s "$signal" "$CONTAINER" >/dev/null
  else
    kill -"$signal" "$PID"
  fi
}

wait_exit() {
  local start_ns="$1" signal="$2" i running rc exit_code end_ns
  if [[ "$MODE" == "image" ]]; then
    for i in $(seq 1 $((GRACE_SECONDS * 10))); do
      running="$("$CONTAINER_CMD" inspect -f '{{.State.Running}}' "$CONTAINER" 2>/dev/null || echo false)"
      [[ "$running" != "true" ]] && break
      sleep 0.1
    done
    if [[ "$running" == "true" ]]; then
      echo "FAIL $signal shutdown: container still running after ${GRACE_SECONDS}s"
      return 1
    fi
    exit_code="$("$CONTAINER_CMD" inspect -f '{{.State.ExitCode}}' "$CONTAINER" 2>/dev/null || echo 1)"
  else
    for i in $(seq 1 $((GRACE_SECONDS * 10))); do
      kill -0 "$PID" 2>/dev/null || break
      sleep 0.1
    done
    if kill -0 "$PID" 2>/dev/null; then
      echo "FAIL $signal shutdown: host still running after ${GRACE_SECONDS}s"
      return 1
    fi
    rc=0
    wait "$PID" 2>/dev/null || rc=$?
    exit_code=$rc
  fi
  end_ns=$(date +%s%N)
  if [[ "$exit_code" != "0" ]]; then
    echo "FAIL $signal shutdown: exit $exit_code"
    return 1
  fi
  echo "ok $signal shutdown (exit 0, $(( (end_ns - start_ns) / 1000000 ))ms)"
  return 0
}

run_idle() {
  local signal="$1" start_ns
  start_service || return 1
  start_ns=$(date +%s%N)
  send_signal "$signal"
  wait_exit "$start_ns" "$signal" || {
    echo "--- service log ---"
    cat "$TMP/service.log" 2>/dev/null || true
    "$CONTAINER_CMD" logs "$CONTAINER" 2>/dev/null | tail -40 || true
    return 1
  }
  echo "ok idle $signal shutdown"
}

run_active() {
  local signal="$1" start_ns client status
  start_service || return 1
  rm -f "$TMP/partial" "$TMP/active-response"

  python3 - "$PORT" "$TMP/partial" "$TMP/active-response" >"$TMP/active-client.log" 2>&1 <<'PY' &
import socket
import sys
import time

port, flag, output = sys.argv[1:4]
body = b'{"repository":"not-a-repo"}' + b" " * (8192 - len(b'{"repository":"not-a-repo"}'))
assert len(body) == 8192
sock = socket.create_connection(("127.0.0.1", int(port)), timeout=10)
request = (
    b"POST /api/scan HTTP/1.1\r\n"
    b"Host: 127.0.0.1:" + port.encode() + b"\r\n"
    b"Content-Type: application/json\r\n"
    b"Content-Length: 8192\r\n"
    b"Connection: close\r\n\r\n"
)
sock.sendall(request + body[:100])
open(flag, "w").write("partial")
time.sleep(1.0)
sock.sendall(body[100:])
response = b""
while True:
    chunk = sock.recv(65536)
    if not chunk:
        break
    response += chunk
open(output, "wb").write(response)
print(response.split(b"\r\n", 1)[0].decode(errors="replace") if response else "NO_RESPONSE")
PY
  local client=$!

  for _ in $(seq 1 200); do
    [[ -f "$TMP/partial" ]] && break
    sleep 0.02
  done
  if [[ ! -f "$TMP/partial" ]]; then
    echo "FAIL active $signal: client did not send a partial body"
    wait "$client" 2>/dev/null || true
    cat "$TMP/active-client.log" >&2 || true
    return 1
  fi

  start_ns=$(date +%s%N)
  send_signal "$signal"
  if ! wait "$client"; then
    echo "FAIL active $signal: request client failed"
    cat "$TMP/active-client.log" >&2 || true
    return 1
  fi
  wait_exit "$start_ns" "$signal" || {
    echo "--- service log ---"
    cat "$TMP/service.log" 2>/dev/null || true
    "$CONTAINER_CMD" logs "$CONTAINER" 2>/dev/null | tail -40 || true
    return 1
  }

  status=$(head -1 "$TMP/active-response" | awk '{print $2}')
  if [[ "$status" != "400" ]]; then
    echo "FAIL active $signal: expected 400 after signal, got ${status:-none}"
    return 1
  fi
  echo "ok active $signal shutdown (response 400 after signal)"
}

if [[ -z "$PORT" ]]; then
  PORT="$(free_port)"
fi

failures=0
for signal in TERM INT; do
  run_idle "$signal" || failures=$((failures + 1))
  run_active "$signal" || failures=$((failures + 1))
done

if (( failures > 0 )); then
  echo "SHUTDOWN_FAILED ($failures failures)" >&2
  exit 1
fi
echo "PASS $MODE shutdown (idle/active TERM/INT)"