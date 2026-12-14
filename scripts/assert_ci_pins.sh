#!/usr/bin/env bash
set -euo pipefail

workflow=${1:-.github/workflows/ci.yml}

python3 - "$workflow" <<'PY'
import re
import sys

path = sys.argv[1]
expected = {
    "gates": (
        "actions/checkout@11d5960a326750d5838078e36cf38b85af677262",
        "dtolnay/rust-toolchain@e3de266d830a87de7ef0d2a8fd0427848d6e58f1",
    ),
    "container": (
        "actions/checkout@11d5960a326750d5838078e36cf38b85af677262",
        "dtolnay/rust-toolchain@e3de266d830a87de7ef0d2a8fd0427848d6e58f1",
    ),
}
rust = "1.100.1"

try:
    lines = open(path, encoding="utf-8").read().splitlines()
except OSError as exc:
    print(f"FAIL: cannot read {path}: {exc}", file=sys.stderr)
    raise SystemExit(1)

jobs = {}
current = None
in_jobs = False
for lineno, line in enumerate(lines, 1):
    if re.match(r"^jobs:\s*$", line):
        in_jobs = True
        continue
    if not in_jobs:
        continue
    job_match = re.match(r"^  ([A-Za-z0-9_-]+):\s*$", line)
    if job_match:
        current = job_match.group(1)
        jobs[current] = {"uses": [], "toolchain": []}
        continue
    if current is None:
        continue
    uses_match = re.match(r"^ {6}-\s+uses:\s*(\S+)\s*$", line)
    if uses_match:
        jobs[current]["uses"].append((lineno, uses_match.group(1)))
        continue
    tool_match = re.match(r'^ {10}toolchain:\s*"([^"]+)"\s*$', line)
    if tool_match:
        jobs[current]["toolchain"].append((lineno, tool_match.group(1)))

errors = []
for job in ("gates", "container"):
    if job not in jobs:
        errors.append(f"missing job {job!r}")
        continue
    data = jobs[job]
    actual_uses = [sha for _, sha in data["uses"]]
    if actual_uses != list(expected[job]):
        errors.append(
            f"{job}: action declarations {actual_uses!r} != expected {list(expected[job])!r}"
        )
    actual_toolchain = [value for _, value in data["toolchain"]]
    if actual_toolchain != [rust]:
        errors.append(
            f"{job}: toolchain inputs {actual_toolchain!r} != expected ['{rust}']"
        )

extra = sorted(set(jobs) - {"gates", "container"})
if extra:
    errors.append(f"unexpected jobs: {extra!r}")

if errors:
    print("FAIL: pinned CI inputs are not valid", file=sys.stderr)
    for error in errors:
        print(f"  - {error}", file=sys.stderr)
    raise SystemExit(1)

print(f"PASS: {path} pins both jobs to approved actions and Rust {rust}")
PY
