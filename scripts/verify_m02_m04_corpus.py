#!/usr/bin/env python3
"""Verify the hash-pinned M02/M04 corrected shared corpus.

Layout:
  <root>/cargo/Cargo.toml
  <root>/cargo/crates/local/Cargo.toml
  <root>/cargo/Cargo.lock
  <root>/cargo/metadata.json
  <root>/npm/package-lock.json
  <root>/npm/metadata.json
  <root>/ripgrep.lock
  <root>/npm-public.json

The four public-data hashes below are fixed by R02/SOURCES. Missing files are a
skip in default CI; with RUN_FROZEN_DIFFERENCES=1, ci.sh treats nonzero as failure.
"""

from __future__ import annotations

import argparse
import hashlib
import os
import pathlib
import sys

EXPECTED = {
    "npm/package-lock.json": "c45641cffc6ea80dd247958a2f8ab0bbee3a074a5f823cefc53915bcbed3ca92",
    "npm/metadata.json": "8219e64f27b088f17b5d1aaf04c21ffc3d8c4a9c7bd03a37903e0b5f7c6ee5a9",
    "ripgrep.lock": "4216c9689e2f80812a51abde30731dbbf5f36d404fda3945bb50f10973336361",
    "npm-public.json": "a6939d16fbbfd2705a4885cfccbf509f4853b57876d0dd2399fac52124d1646d",
}

REQUIRED = [
    "cargo/Cargo.toml",
    "cargo/crates/local/Cargo.toml",
    "cargo/Cargo.lock",
    "cargo/metadata.json",
    "npm/package-lock.json",
    "npm/metadata.json",
    "ripgrep.lock",
    "npm-public.json",
]


def sha256(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument(
        "--root",
        type=pathlib.Path,
        default=pathlib.Path(os.environ["NIGHTJAR_M02_CORPUS"])
        if os.environ.get("NIGHTJAR_M02_CORPUS")
        else None,
    )
    args = ap.parse_args()
    root: pathlib.Path | None = args.root

    if root is None or not root.is_dir():
        print("SKIP M02/M04 external corpus not acquired")
        return 2

    missing = [rel for rel in REQUIRED if not (root / rel).is_file()]
    if missing:
        print("MISSING M02/M04 corpus files:")
        for rel in missing:
            print(f"  {rel}")
        return 1

    for rel, expected in EXPECTED.items():
        actual = sha256(root / rel)
        if actual != expected:
            print(f"HASH MISMATCH {rel}: {actual} != {expected}")
            return 1

    cargo_toml = (root / "cargo/Cargo.toml").read_text(errors="replace")
    member = (root / "cargo/crates/local/Cargo.toml").read_text(errors="replace")
    if "0.3.0" not in cargo_toml:
        print("MISSING synthetic workspace version 0.3.0 in cargo/Cargo.toml")
        return 1
    if "fixture-app" not in cargo_toml or "fixture-lib" not in cargo_toml:
        print("MISSING fixture-app/fixture-lib in cargo/Cargo.toml")
        return 1
    if "renamed" not in cargo_toml and "renamed" not in member:
        print("MISSING renamed path dependency in cargo/Cargo.toml or member manifest")
        return 1

    print("M02/M04 corrected shared corpus OK:")
    for rel, expected in EXPECTED.items():
        print(f"  {rel} {expected}")
    print("  cargo workspace 0.3.0 with fixture-app/fixture-lib/renamed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
