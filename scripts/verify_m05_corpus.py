#!/usr/bin/env python3
"""Verify the pinned M05 offline comparator corpus by actually executing OSV-Scanner.

Layout:
  <root>/affected/package-lock.json
  <root>/prior/package-lock.json
  <root>/comparator.json
  <root>/cache/osv-scalibr/npm/all.zip   (sole MAL-2025-48401.json member)

Required:
  --root CORPUS
  --osv PATH          OSV-Scanner v2.7.1 linux amd64 (SHA-256 fb7dab19...)

The verifier:
  * checks the MAL fixture and sole ZIP member hash;
  * checks both lockfile hashes;
  * executes OSV-Scanner offline against the cache, accepting its findings exit
    status 1 but requiring valid JSON and a non-empty result;
  * canonicalizes only `results[].source.path` to its corpus-relative path and
    compares complete canonical JSON, not selected tuple fields;
  * checks exactly one expected tuple and no 1.10.1 result;
  * optionally runs the ignored Nightjar M05 test with the same corpus.

`--two-directory` copies the corpus to two different absolute directories, runs
both through the full check (including the optional Nightjar test), and requires
identical canonical SHA-256. The raw comparator file hash remains the historical
`a129849b...`; canonicalization never rewrites it.

`--self-test` builds negative variants and requires each to be rejected:
invalid lockfile, modified lockfile metadata, modified non-path comparator field,
hand-written tuple-only comparator, and an incorrect comparator executable.

Exit 0 only on a valid full execution; 1 on any mismatch; 2 when the corpus or
OSV binary is not supplied.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import zipfile

MAL_SHA256 = "9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6"
OSV_SHA256 = "fb7dab19a8bd9bbe5c3189f09d4b7ee1820c9553a23bac202648a56efd2f6ee8"
AFFECTED_SHA256 = "bb9639793cfe640b409179d29709e8735fee153739acfd48d41e077de4daaf1d"
PRIOR_SHA256 = "c66dcb307687c463363ad5eb79b47b87634a8a6b5a36170964b149cf60e5fc23"
COMPARATOR_SHA256 = "a129849b4da084962c0687e68470d5372e248bc0b344f8583d8da48ca7e82d31"
M05_CANONICAL_VERSION = "m05-path-v1"
LOCKFILE_RELS = ("affected/package-lock.json", "prior/package-lock.json")
NAME = "supplychain-firewall-benchmark-hello"
EXPECTED_TUPLE = (NAME, "1.10.2", "MAL-2025-48401")


def sha256(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def tuples(comparator: dict) -> set[tuple[str, str, str]]:
    out = set()
    for result in comparator.get("results", []):
        for package in result.get("packages", []):
            for vuln in package.get("vulnerabilities", []):
                out.add(
                    (
                        package["package"]["name"],
                        package["package"]["version"],
                        vuln["id"],
                    )
                )
    return out


def canonicalize_m05(
    value: object,
    root: pathlib.Path,
    in_source: bool = False,
    in_result: bool = False,
) -> object:
    """Canonicalize M05 path-independent output.

    Only `results[].source.path` is normalized: absolute paths are replaced by
    their corpus-relative path, with a suffix fallback for a historical
    comparator copied to a new root. No other field changes.
    """
    if isinstance(value, dict):
        out = {}
        for key, child in value.items():
            if key == "path" and in_source and isinstance(child, str) and os.path.isabs(child):
                rel = os.path.relpath(child, root)
                if rel == ".." or rel.startswith(".." + os.sep):
                    for candidate in LOCKFILE_RELS:
                        if child == str(root / candidate) or child.endswith("/" + candidate):
                            rel = candidate
                            break
                out[key] = rel
            elif key == "results" and isinstance(child, list):
                out[key] = [
                    canonicalize_m05(item, root, in_source=False, in_result=True)
                    for item in child
                ]
            elif key == "source" and in_result:
                out[key] = canonicalize_m05(child, root, in_source=True, in_result=False)
            else:
                out[key] = canonicalize_m05(
                    child, root, in_source=False, in_result=False
                )
        return out
    if isinstance(value, list):
        return [
            canonicalize_m05(item, root, in_source=in_source, in_result=in_result)
            for item in value
        ]
    return value


def canonical_m05_bytes(value: object, root: pathlib.Path) -> bytes:
    normalized = canonicalize_m05(value, root)
    return json.dumps(
        normalized, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")


def canonical_m05_sha256(value: object, root: pathlib.Path) -> str:
    return hashlib.sha256(canonical_m05_bytes(value, root)).hexdigest()


def check(root: pathlib.Path, osv: pathlib.Path, run_cargo_test: bool = False) -> tuple[bool, str]:
    fixture = (
        pathlib.Path(__file__).resolve().parents[1]
        / "crates/nightjar-scanner/tests/fixtures/m05/MAL-2025-48401.json"
    )
    if not fixture.is_file() or sha256(fixture) != MAL_SHA256:
        return False, "M05 MAL fixture missing or hash mismatch"

    if sha256(osv) != OSV_SHA256:
        return False, f"OSV executable hash mismatch: {sha256(osv)}"

    for rel, expected in (
        ("affected/package-lock.json", AFFECTED_SHA256),
        ("prior/package-lock.json", PRIOR_SHA256),
    ):
        path = root / rel
        if not path.is_file():
            return False, f"missing M05 corpus file: {rel}"
        actual = sha256(path)
        if actual != expected:
            return False, f"M05 hash mismatch {rel}: {actual} != {expected}"

    cache_zip = root / "cache/osv-scalibr/npm/all.zip"
    if not cache_zip.is_file():
        return False, "missing M05 offline cache zip"
    with zipfile.ZipFile(cache_zip) as zf:
        members = [n for n in zf.namelist() if not n.endswith("/")]
        if members != ["MAL-2025-48401.json"]:
            return False, f"cache zip must contain only MAL-2025-48401.json, got {members}"
        member = zf.read("MAL-2025-48401.json")
        if hashlib.sha256(member).hexdigest() != MAL_SHA256:
            return False, "cache MAL member hash mismatch"

    comparator = json.loads((root / "comparator.json").read_text())
    if tuples(comparator) != {EXPECTED_TUPLE}:
        return False, f"comparator tuples are not exactly {EXPECTED_TUPLE}: {sorted(tuples(comparator))}"
    if any(name == NAME and version == "1.10.1" for name, version, _ in tuples(comparator)):
        return False, "comparator unexpectedly includes 1.10.1"

    env = os.environ.copy()
    env["OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY"] = str(root / "cache")
    proc = subprocess.run(
        [
            str(osv),
            "scan",
            "source",
            "--offline",
            "--format=json",
            "--lockfile",
            str(root / "affected/package-lock.json"),
            "--lockfile",
            str(root / "prior/package-lock.json"),
        ],
        text=True,
        capture_output=True,
        env=env,
    )
    if proc.returncode not in (0, 1):
        return False, f"OSV-Scanner failed with exit {proc.returncode}: {proc.stderr[:1000]}"
    try:
        actual = json.loads(proc.stdout)
    except json.JSONDecodeError as exc:
        return False, f"OSV-Scanner stdout is not JSON: {exc}"
    if not actual.get("results"):
        return False, "OSV-Scanner produced no results"

    if canonical_m05_sha256(actual, root) != canonical_m05_sha256(comparator, root):
        return False, "actual OSV output differs from comparator.json beyond canonicalized source paths"

    if tuples(actual) != {EXPECTED_TUPLE}:
        return False, f"actual OSV tuples are not exactly {EXPECTED_TUPLE}: {sorted(tuples(actual))}"

    if run_cargo_test:
        repo = pathlib.Path(__file__).resolve().parents[1]
        env["NIGHTJAR_M05_CORPUS"] = str(root)
        cargo = subprocess.run(
            [
                "cargo",
                "test",
                "--locked",
                "--offline",
                "-p",
                "nightjar-scanner",
                "--no-default-features",
                "--test",
                "m05",
                "same_record_agrees_with_offline_osv_scanner",
                "--",
                "--ignored",
                "--exact",
            ],
            text=True,
            capture_output=True,
            env=env,
            cwd=repo,
        )
        if cargo.returncode != 0:
            return False, f"Nightjar M05 differential failed:\n{cargo.stdout[-2000:]}\n{cargo.stderr[-2000:]}"
        if "1 passed; 0 failed" not in cargo.stdout:
            return False, "Nightjar M05 differential did not report 1 passed"

    return True, ""


def run(root: pathlib.Path, osv: pathlib.Path, run_cargo_test: bool) -> int:
    ok, reason = check(root, osv, run_cargo_test)
    if not ok:
        print(f"M05 REJECTED: {reason}")
        return 1
    comparator = json.loads((root / "comparator.json").read_text())
    raw_hash = sha256(root / "comparator.json")
    canonical_hash = canonical_m05_sha256(comparator, root)
    if raw_hash != COMPARATOR_SHA256:
        print(f"M05 REJECTED: raw comparator hash mismatch: {raw_hash}")
        return 1
    print("M05 offline comparator execution OK:")
    print(f"  OSV-Scanner 2.7.1 {OSV_SHA256}")
    print(f"  affected {AFFECTED_SHA256}")
    print(f"  prior    {PRIOR_SHA256}")
    print(f"  MAL member {MAL_SHA256}")
    print(f"  comparator raw {raw_hash}")
    print(f"  comparator canonical ({M05_CANONICAL_VERSION}) {canonical_hash}")
    print(f"  tuple {EXPECTED_TUPLE[0]} {EXPECTED_TUPLE[1]} {EXPECTED_TUPLE[2]}")
    if run_cargo_test:
        print("  Nightjar differential 1/1 PASS")
    return 0


def two_directory(root: pathlib.Path, osv: pathlib.Path, run_cargo_test: bool) -> tuple[bool, str]:
    with tempfile.TemporaryDirectory(prefix="nj-m05-two-") as tmp:
        tmp = pathlib.Path(tmp)
        dirs = []
        for label in ("a", "b"):
            destination = tmp / label
            shutil.copytree(root, destination)
            dirs.append(destination)

        canonical_bytes = []
        for label, directory in zip(("A", "B"), dirs):
            ok, reason = check(directory, osv, run_cargo_test)
            if not ok:
                return False, f"directory {label} {directory} rejected: {reason}"
            raw_hash = sha256(directory / "comparator.json")
            if raw_hash != COMPARATOR_SHA256:
                return False, f"directory {label} raw comparator hash mismatch: {raw_hash}"
            comparator = json.loads((directory / "comparator.json").read_text())
            canonical_value = canonical_m05_bytes(comparator, directory)
            canonical_hash = hashlib.sha256(canonical_value).hexdigest()
            canonical_bytes.append(canonical_value)
            print(f"  directory {label} {directory}")
            print(f"    raw comparator {raw_hash}")
            print(f"    canonical ({M05_CANONICAL_VERSION}) {canonical_hash}")

        if canonical_bytes[0] != canonical_bytes[1]:
            return False, "canonical bytes differ between directories"
        print("M05 TWO-DIRECTORY CANONICAL OK: identical canonical bytes and SHA-256")
        if run_cargo_test:
            print("  Nightjar differential 1/1 PASS in both directories")
        return True, ""


def self_test(root: pathlib.Path, osv: pathlib.Path) -> int:
    if not root.is_dir() or not osv.is_file():
        print("SELF-TEST requires a valid --root and --osv")
        return 2

    with tempfile.TemporaryDirectory(prefix="nj-m05-neg-") as tmp:
        tmp = pathlib.Path(tmp)
        cases: list[tuple[str, pathlib.Path, pathlib.Path]] = []

        # Invalid lockfile.
        bad_lock = tmp / "invalid-lock"
        shutil.copytree(root, bad_lock)
        (bad_lock / "affected/package-lock.json").write_text("not JSON\n")
        cases.append(("invalid lockfile", bad_lock, osv))

        # Modified lockfile metadata: vulnerable version changed to 1.10.1.
        metadata = tmp / "modified-metadata"
        shutil.copytree(root, metadata)
        lock = json.loads((metadata / "affected/package-lock.json").read_text())
        changed = False
        for package in lock.get("packages", {}).values():
            if package.get("name") == NAME and package.get("version") == "1.10.2":
                package["version"] = "1.10.1"
                changed = True
        if not changed:
            return 1, "modified-metadata fixture did not contain 1.10.2"
        (metadata / "affected/package-lock.json").write_text(json.dumps(lock))
        cases.append(("modified metadata", metadata, osv))

        # Modified non-path comparator field (experimental_config).
        modified = tmp / "modified-comparator"
        shutil.copytree(root, modified)
        comp = json.loads((modified / "comparator.json").read_text())
        comp["experimental_config"] = {"tampered": True}
        (modified / "comparator.json").write_text(json.dumps(comp))
        cases.append(("modified non-path comparator field", modified, osv))

        # Hand-written tuple-only comparator.
        handwritten = tmp / "handwritten-comparator"
        shutil.copytree(root, handwritten)
        (handwritten / "comparator.json").write_text(
            json.dumps(
                {
                    "results": [
                        {
                            "packages": [
                                {
                                    "package": {"name": NAME, "version": "1.10.2"},
                                    "vulnerabilities": [{"id": "MAL-2025-48401"}],
                                }
                            ]
                        }
                    ]
                }
            )
        )
        cases.append(("hand-written comparator", handwritten, osv))

        # Incorrect comparator executable.
        wrong_osv = tmp / "wrong-osv"
        shutil.copyfile("/bin/true", wrong_osv)
        wrong_osv.chmod(0o755)
        cases.append(("incorrect comparator executable", root, wrong_osv))

        failures = 0
        for label, corpus, executable in cases:
            ok, reason = check(corpus, executable, run_cargo_test=False)
            if ok:
                print(f"NEGATIVE FAILED TO REJECT: {label}")
                failures += 1
            else:
                print(f"NEGATIVE REJECTED: {label} ({reason})")
        if failures:
            return 1
        print("M05 NEGATIVE TESTS REJECTED OK")
        return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=pathlib.Path, default=None)
    ap.add_argument("--osv", type=pathlib.Path, default=None)
    ap.add_argument("--run-cargo-test", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--two-directory", action="store_true")
    args = ap.parse_args()

    root = args.root or (
        pathlib.Path(os.environ["NIGHTJAR_M05_CORPUS"])
        if os.environ.get("NIGHTJAR_M05_CORPUS")
        else None
    )
    osv = args.osv or (
        pathlib.Path(os.environ["OSV_SCANNER"]) if os.environ.get("OSV_SCANNER") else None
    )

    if args.self_test:
        if root is None or osv is None:
            print("SELF-TEST requires --root and --osv")
            return 2
        return self_test(root, osv)

    if args.two_directory:
        if root is None or osv is None:
            print("TWO-DIRECTORY requires --root and --osv")
            return 2
        ok, reason = two_directory(root, osv, args.run_cargo_test)
        if not ok:
            print(f"M05 TWO-DIRECTORY REJECTED: {reason}")
            return 1
        return 0

    if root is None or osv is None or not root.is_dir() or not osv.is_file():
        print("SKIP M05 external corpus or OSV executable not acquired")
        return 2
    return run(root, osv, args.run_cargo_test)


if __name__ == "__main__":
    raise SystemExit(main())
