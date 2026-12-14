#!/usr/bin/env python3
"""Regression tests for the staging/strict third-party notice generator."""

from __future__ import annotations

import hashlib
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

GEN = Path(__file__).resolve().parents[1] / "scripts/gen_third_party_notices.py"
MIT = """MIT License

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND.
"""

AUTHORS_MIT = """LICENSE:
        This project is triple-licensed under the MIT License, the Apache
        License, Version 2.0, and the GNU Lesser General Public License,
        Version 2.1+.

AUTHORS-MIT:
        Permission is hereby granted, free of charge, to any person obtaining a
        copy of this software and associated documentation files (the
        "Software"), to deal in the Software without restriction.

        The above copyright notice and this permission notice shall be included
        in all copies or substantial portions of the Software.

        THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND.

COPYRIGHT: (ordered alphabetically)
        Copyright (C) 2026 Example Authors

AUTHORS: (ordered alphabetically)
        Example Author <example@example.com>
"""


def crate(root: Path, name: str, version: str, license_expr: str, files: dict[str, str]) -> None:
    d = root / f"{name}-{version}"
    d.mkdir(parents=True)
    (d / "Cargo.toml").write_text(
        f'[package]\nname = "{name}"\nversion = "{version}"\nlicense = "{license_expr}"\n'
        f'repository = "https://example.com/{name}"\n'
    )
    for rel, content in files.items():
        p = d / rel
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(content)


def tree_hash(root: Path) -> str:
    h = hashlib.sha256()
    for p in sorted(root.rglob("*")):
        if p.is_file():
            h.update(p.relative_to(root).as_posix().encode())
            h.update(b"\0")
            h.update(p.read_bytes())
            h.update(b"\0")
    return h.hexdigest()


def run_gen(vendor: Path, out: Path, licenses: Path, allow_gaps: bool = False) -> subprocess.CompletedProcess:
    cmd = [
        sys.executable,
        str(GEN),
        "--vendor",
        str(vendor),
        "--out",
        str(out),
        "--license-dir",
        str(licenses),
    ]
    if allow_gaps:
        cmd.append("--allow-gaps")
    return subprocess.run(cmd, text=True, capture_output=True)


def main() -> int:
    with tempfile.TemporaryDirectory(prefix="nj-gen-test-") as tmp:
        root = Path(tmp)
        vendor = root / "vendor"
        vendor.mkdir()

        crate(
            vendor,
            "good",
            "1.0.0",
            "MIT",
            {
                "LICENSE": MIT,
                "sub/LICENSE": MIT,
                "src/lib.rs": "",
            },
        )
        crate(
            vendor,
            "authors",
            "1.0.0",
            "MIT OR Apache-2.0 OR LGPL-2.1-or-later",
            {"AUTHORS": AUTHORS_MIT},
        )

        out = root / "out" / "THIRD_PARTY_NOTICES.md"
        licenses = root / "out" / "licenses"

        # Stale sentinel must be removed by the replace-after-validation path.
        out.parent.mkdir(parents=True)
        out.write_text("OLD")
        licenses.mkdir()
        (licenses / "stale.sentinel").write_text("stale")

        first = run_gen(vendor, out, licenses)
        if first.returncode != 0:
            print(first.stdout, first.stderr)
            raise SystemExit("FAIL: strict generation with AUTHORS evidence exited nonzero")
        if (licenses / "stale.sentinel").exists():
            raise SystemExit("FAIL: stale sentinel survived replacement")
        if not (licenses / "good-1.0.0" / "sub/LICENSE").is_file():
            raise SystemExit("FAIL: nested LICENSE was not retained")
        if not (licenses / "authors-1.0.0" / "AUTHORS").is_file():
            raise SystemExit("FAIL: AUTHORS evidence file was not retained")
        if (licenses / "authors-1.0.0" / "LICENSE").exists():
            raise SystemExit("FAIL: LICENSE was fabricated for AUTHORS evidence")
        text = out.read_text()
        if "authors 1.0.0: AUTHORS evidence" not in text:
            raise SystemExit("FAIL: AUTHORS evidence row missing")
        if "None." not in text.split("## License gaps")[-1]:
            raise SystemExit("FAIL: expected no license gaps")

        first_hash = tree_hash(out.parent)
        second = run_gen(vendor, out, licenses)
        if second.returncode != 0:
            print(second.stdout, second.stderr)
            raise SystemExit("FAIL: second strict generation failed")
        if tree_hash(out.parent) != first_hash:
            raise SystemExit("FAIL: two clean generations differ")

        # Deliberately missing required notice must fail and preserve old output.
        missing_vendor = root / "vendor-missing"
        shutil.copytree(vendor, missing_vendor)
        (missing_vendor / "good-1.0.0" / "LICENSE").unlink()
        (missing_vendor / "good-1.0.0" / "sub" / "LICENSE").unlink()
        old_out = root / "old" / "THIRD_PARTY_NOTICES.md"
        old_licenses = root / "old" / "licenses"
        old_out.parent.mkdir(parents=True)
        old_out.write_text("KEEP-ME")
        old_licenses.mkdir()
        (old_licenses / "old.sentinel").write_text("keep")

        failed = run_gen(missing_vendor, old_out, old_licenses)
        if failed.returncode == 0:
            raise SystemExit("FAIL: missing required notice did not fail")
        if old_out.read_text() != "KEEP-ME":
            raise SystemExit("FAIL: old output was replaced before validation")
        if not (old_licenses / "old.sentinel").exists():
            raise SystemExit("FAIL: old license tree was replaced before validation")

        print("LICENSE GENERATOR REGRESSIONS OK")
        print("  nested + AUTHORS evidence retained; sentinel removed; failure preserved old output")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
