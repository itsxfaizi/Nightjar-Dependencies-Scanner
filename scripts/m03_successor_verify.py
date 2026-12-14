#!/usr/bin/env python3
"""Verify the durable M03 successor fixture and its ZIP/loose identity."""
import hashlib
import json
import pathlib
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parents[1] / "crates/nightjar-scanner/tests/fixtures/m03-successor"
BASELINE = json.loads((ROOT / "BASELINE.json").read_text())
ADVISORY = "GHSA-p6mc-m468-83gw.json"


def sha(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def check(path: str, expected: str) -> None:
    actual = sha(ROOT / path)
    if actual != expected:
        raise SystemExit(f"hash mismatch: {path}: {actual} != {expected}")


check(ADVISORY, BASELINE["successor"]["sha256"])
check("cache/osv-scalibr/npm/all.zip", BASELINE["successor"]["zip_sha256"])
check("comparator.json", BASELINE["successor"]["comparator_sha256"])
for path, meta in BASELINE["lockfiles"].items():
    check(path, meta["sha256"])

with zipfile.ZipFile(ROOT / "cache/osv-scalibr/npm/all.zip") as archive:
    names = archive.namelist()
    if names != [ADVISORY]:
        raise SystemExit(f"unexpected ZIP members: {names}")
    member = archive.read(ADVISORY)
if hashlib.sha256(member).hexdigest() != BASELINE["successor"]["zip_member_sha256"]:
    raise SystemExit("ZIP member hash mismatch")
if member != (ROOT / ADVISORY).read_bytes():
    raise SystemExit("ZIP member bytes differ from loose advisory")

print("M03 successor fixture OK:")
print(f"  advisory {BASELINE['successor']['sha256']}")
print(f"  zip member {BASELINE['successor']['zip_member_sha256']}")
print(f"  comparator {BASELINE['successor']['comparator_sha256']}")
