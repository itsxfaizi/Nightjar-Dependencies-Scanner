#!/usr/bin/env python3
"""Generate deterministic third-party notices and license texts from container/vendor.

Usage:
  python3 scripts/gen_third_party_notices.py \
    --vendor container/vendor \
    --out THIRD_PARTY_NOTICES.md \
    --license-dir container/licenses/third-party

The generator:
  * copies LICENSE/COPYING/NOTICE/UNLICENSE and AUTHORS/COPYRIGHT files,
    including nested paths, preserving the path below each crate;
  * overlays recovered upstream license files from container/licenses/recovered,
    with SHA-256 provenance;
  * recognizes an upstream AUTHORS file containing MIT/Apache/LGPL permission
    text and COPYRIGHT lines as licensing evidence, without fabricating a
    LICENSE file;
  * writes a sorted, timestamp-free markdown/CSV bundle in an empty staging
    directory;
  * validates the staged bundle, then replaces the previous output only after
    successful validation;
  * exits nonzero when a vendored crate declares a license but has neither
    license/notice text nor AUTHORS licensing evidence, unless --allow-gaps.

It does not infer copyright holders or license text. Gaps are listed, not
silently assigned.
"""

from __future__ import annotations

import argparse
import csv
import json
import os
import re
import shutil
import sys
import tempfile
from pathlib import Path

LICENSE_RE = re.compile(r"(?i)(LICEN[CS]E|COPYING|NOTICE|UNLICENSE)")
ATTRIBUTION_RE = re.compile(r"(?i)(AUTHORS|COPYRIGHT)")
SKIP_DIRS = {".git", "target", "node_modules"}


def parse_manifest(path: Path) -> tuple[str, str, str, str]:
    name = version = license_expr = repo = ""
    for line in path.read_text(errors="replace").splitlines():
        if not name:
            m = re.match(r'\s*name\s*=\s*"([^"]*)"', line)
            if m:
                name = m.group(1)
        if not version:
            m = re.match(r'\s*version\s*=\s*"([^"]*)"', line)
            if m:
                version = m.group(1)
        if not license_expr:
            m = re.match(r'\s*license\s*=\s*"([^"]*)"', line)
            if m:
                license_expr = m.group(1)
        if not repo:
            m = re.match(r'\s*repository\s*=\s*"([^"]*)"', line)
            if m:
                repo = m.group(1)
    return (
        name or path.parent.name,
        version or "unknown",
        license_expr or "NOASSERTION",
        repo,
    )


def sha256(path: Path) -> str:
    import hashlib

    return hashlib.sha256(path.read_bytes()).hexdigest()


def collect_files(crate_dir: Path) -> list[tuple[str, Path]]:
    files: list[tuple[str, Path]] = []
    for path in sorted(crate_dir.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(crate_dir)
        if any(part in SKIP_DIRS for part in rel.parts):
            continue
        if LICENSE_RE.search(path.name) or ATTRIBUTION_RE.search(path.name):
            files.append((str(rel), path))
    return files


def authors_evidence(path: Path) -> dict | None:
    """Return evidence metadata for an AUTHORS file containing license text."""
    text = path.read_text(errors="replace")
    if "AUTHORS-MIT:" not in text:
        return None
    if "Permission is hereby granted" not in text:
        return None
    if "COPYRIGHT:" not in text:
        return None
    holders = re.findall(r"Copyright \(C\) [^\n]+", text)
    return {
        "kind": "AUTHORS",
        "elected": "MIT",
        "copyright_holders": holders,
        "has_apache": "AUTHORS-ASL:" in text,
        "has_lgpl": "AUTHORS-LGPL:" in text,
        "mit_section": "AUTHORS-MIT:",
    }


def load_recovered(recovered_root: Path) -> tuple[dict[str, dict], dict[str, Path]]:
    provenance = recovered_root / "PROVENANCE.json"
    if not provenance.is_file():
        return {}, {}
    data = json.loads(provenance.read_text())
    entries: dict[str, dict] = {}
    dirs: dict[str, Path] = {}
    for item in data.get("crates", []):
        key = f'{item["package"]} {item["version"]}'
        entries[key] = item
        crate_dir = recovered_root / item["crate_dir"]
        if not crate_dir.is_dir():
            raise SystemExit(f"recovered provenance references missing directory: {crate_dir}")
        for record in item.get("files", []):
            path = crate_dir / record["path"]
            if not path.is_file():
                raise SystemExit(f"recovered file missing: {path}")
            if sha256(path) != record["sha256"]:
                raise SystemExit(f"recovered checksum mismatch: {path}")
        dirs[item["crate_dir"]] = crate_dir
    return entries, dirs


def build_bundle(
    vendor: Path,
    recovered_root: Path,
    out: Path,
    license_dir: Path,
) -> tuple[list[tuple], list[tuple[str, str, str, str, str]]]:
    recovered, recovered_dirs = load_recovered(recovered_root)

    rows: list[tuple] = []
    gaps: list[tuple[str, str, str, str, str]] = []
    nested: list[tuple[str, str, list[str]]] = []
    evidence_entries: list[tuple[str, str, str, str, list[str]]] = []

    for crate_dir in sorted(p for p in vendor.iterdir() if p.is_dir()):
        name, version, license_expr, repo = parse_manifest(crate_dir / "Cargo.toml")
        files = collect_files(crate_dir)
        rec = recovered.get(f"{name} {version}")
        if rec is not None:
            rec_dir = recovered_dirs.get(rec["crate_dir"])
            if rec_dir is not None:
                for path in sorted(p for p in rec_dir.rglob("*") if p.is_file()):
                    files.append((str(path.relative_to(rec_dir)), path))
        files = sorted({rel: path for rel, path in files}.items())

        license_files = [(rel, path) for rel, path in files if LICENSE_RE.search(path.name)]
        attribution_files = [
            (rel, path)
            for rel, path in files
            if ATTRIBUTION_RE.search(path.name) and not LICENSE_RE.search(path.name)
        ]

        evidence = None
        if not license_files:
            for _rel, path in attribution_files:
                evidence = authors_evidence(path)
                if evidence is not None:
                    break

        dest = license_dir / f"{name}-{version}"
        dest.mkdir(parents=True, exist_ok=True)
        for rel, path in files:
            target = dest / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(path, target)

        if license_files:
            rows.append(
                (
                    name,
                    version,
                    license_expr,
                    repo,
                    len(license_files),
                    len(attribution_files),
                    len(files),
                    "",
                    "",
                )
            )
        elif evidence is not None:
            evidence_entries.append(
                (
                    name,
                    version,
                    evidence["kind"],
                    evidence["elected"],
                    [str(rel) for rel, _ in files],
                )
            )
            rows.append(
                (
                    name,
                    version,
                    license_expr,
                    repo,
                    0,
                    len(attribution_files),
                    len(files),
                    evidence["kind"],
                    evidence["elected"],
                )
            )
        else:
            reason = "declares a license but has no LICENSE/COPYING/NOTICE/UNLICENSE or AUTHORS license evidence"
            if rec is not None and not rec.get("license_text_found"):
                reason = rec.get("note") or reason
            gaps.append((name, version, license_expr, repo, reason))

        if any("/" in rel for rel, _ in files) or len(files) > 1:
            nested.append((name, version, [str(rel) for rel, _ in files]))

    rows.sort(key=lambda r: (r[0].lower(), r[1]))
    gaps.sort(key=lambda r: (r[0].lower(), r[1]))
    nested.sort(key=lambda r: (r[0].lower(), r[1]))

    out.write_text(
        "# Third-party notices\n\n"
        "Nightjar is licensed under the Apache License, Version 2.0 (see `LICENSE`).\n"
        "This file is generated by `scripts/gen_third_party_notices.py` from the locked\n"
        "vendored tree. It is deterministic and timestamp-free. Full license/notice\n"
        "texts are copied under `container/licenses/third-party/<crate>/` with their\n"
        "original relative paths. Recovered upstream files are overlaid from\n"
        "`container/licenses/recovered/<crate>/` and checked against\n"
        "`PROVENANCE.json`. An AUTHORS file containing permission text and COPYRIGHT\n"
        "lines is licensing evidence; no LICENSE file is fabricated for it.\n\n"
        "## Crates\n\n"
        "| Package | Version | License | Upstream | License/notice files | Attribution files | Files | Evidence | Election |\n"
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- |\n"
        + "".join(
            f"| {name} | {version} | {license_expr} | "
            f"[{repo}]({repo}) | {license_count} | {attribution_count} | {file_count} | "
            f"{evidence_kind} | {elected} |\n"
            if repo
            else f"| {name} | {version} | {license_expr} |  | {license_count} | {attribution_count} | {file_count} | "
            f"{evidence_kind} | {elected} |\n"
            for name, version, license_expr, repo, license_count, attribution_count, file_count, evidence_kind, elected in rows
        )
        + f"\n{len(rows)} vendored crates with license/notice files or AUTHORS evidence.\n\n"
        "## Nested and attribution files\n\n"
        "The following crates carry files below the crate root and/or AUTHORS/COPYRIGHT\n"
        "files. Paths are relative to the crate directory and are preserved in the\n"
        "license tree.\n\n"
        + "".join(
            f"- {name} {version}:\n"
            + "".join(f"  - `{path}`\n" for path in paths)
            for name, version, paths in nested
        )
        + "\n## License evidence\n\n"
        "Crates without a LICENSE/COPYING/NOTICE file are accepted only when an\n"
        "AUTHORS file contains explicit permission text and COPYRIGHT lines. The\n"
        "original AUTHORS file is retained verbatim; no LICENSE file is synthesized.\n\n"
        + "".join(
            f"- {name} {version}: {evidence_kind} evidence; elected {elected}; "
            f"files: {', '.join(paths)}.\n"
            for name, version, evidence_kind, elected, paths in evidence_entries
        )
        + "\n## Recovered upstream files\n\n"
        "Files below were overlaid from the commits recorded in each vendored\n"
        "crate's `.cargo_vcs_info.json`. SHA-256 values and source URLs are in\n"
        "`container/licenses/recovered/PROVENANCE.json`.\n\n"
        + "".join(
            f"- {item['package']} {item['version']}: commit `{item['commit']}`; "
            f"files: {', '.join(f['path'] for f in item['files'])}. "
            + (
                "License text recovered.\n"
                if item.get("license_text_found")
                else "AUTHORS is licensing evidence; MIT elected; no LICENSE file fabricated.\n"
            )
            for item in sorted(
                recovered.values(),
                key=lambda i: (i["package"].lower(), i["version"]),
            )
        )
        + "\n## Runtime base, CA bundle and toolchain\n\n"
        "- Runtime base: `gcr.io/distroless/cc-debian13:nonroot@"
        "sha256:c1d567fe26771fdc8e105374fd74518b8c0b0835854e50002155f8bf0c5b3136` "
        "(Google Distroless). Distroless is Apache-2.0; the project Apache-2.0 "
        "`LICENSE` is the same license. Retain upstream attribution.\n"
        "- CA bundle: `/etc/ssl/certs/ca-certificates.crt` from Debian trixie "
        "`ca-certificates` 20250419+deb13u1 in the pinned cc-debian13 runtime "
        "(Debian 13.8), not the Bookworm 20250419~deb12u2 package and not the "
        "Mozilla tip. Debian `ca-certificates` is GPL-2.0-or-later for the "
        "packaging scripts and MPL-2.0 for the Mozilla certificate data. "
        "Source: https://deb.debian.org/debian/pool/main/c/ca-certificates/"
        "ca-certificates_20250419+deb13u1_all.deb and "
        "https://salsa.debian.org/debian/ca-certificates. Mozilla certificate "
        "data source: https://hg.mozilla.org/mozilla-central/raw-file/tip/"
        "security/cert/data/openssl/certdata.txt (Mozilla CA Certificate Program).\n"
        "- Recipient directions: full texts are in `container/licenses/third-party/`;\n"
        "  Debian source and package metadata are at the salsa.debian.org URL above;\n"
        "  Mozilla certdata and the Mozilla CA program are at the hg.mozilla.org URL\n"
        "  above; Distroless and Debian runtime notices are retained from the base\n"
        "  image. Recipients must preserve notices and comply with GPL-2.0-or-later\n"
        "  and MPL-2.0.\n"
        "- Rust toolchain/standard library: `rust:1.100.1-bookworm@"
        "sha256:e8e9a26557403bec5a37ba8b0c3f57ec0992f984ade7dee820071ab418a86b85` "
        "builds the binary; Rust std is statically linked into the application.\n"
        "  Rust is dual-licensed MIT OR Apache-2.0; retain the upstream notices and\n"
        "  source from https://github.com/rust-lang/rust at the pinned toolchain.\n"
        "- glibc: runtime libc is Debian GLIBC 2.41-12+deb13u6 (Debian 13.8) from\n"
        "  the pinned cc-debian13 base. glibc is LGPL-2.1-or-later; the image\n"
        "  links dynamically against it. Provide corresponding source and a written\n"
        "  offer, and preserve the glibc license/notice, with the exact\n"
        "  version/digest recorded at build.\n"
        "- TLS/runtime crypto: runtime `libssl3t64` 3.5.10-1~deb13u1 from Debian\n"
        "`openssl` 3.5.10-1~deb13u1. Source: "
        "https://deb.debian.org/debian/pool/main/o/openssl/"
        "openssl_3.5.10-1~deb13u1_amd64.deb and "
        "https://salsa.debian.org/debian/openssl. OpenSSL 3.0's applicable\n"
        "license/notice and corresponding-source delivery are not verified;\n"
        "treat this as an image blocker, not a source-only blocker.\n"
        "- GCC: the runtime contains `gcc-14-base`, `libgcc-s1`, `libgomp1` and\n"
        "  `libstdc++6` at 14.2.0-19 from source package `gcc-14` (14.2.0-19); the\n"
        "  GCC 14 compiler itself is not necessarily installed. GCC is\n"
        "  GPL-3.0-or-later with the GCC Runtime Library Exception. If GCC or its\n"
        "  runtime libraries are distributed, provide corresponding source, the\n"
        "  exception, and build scripts; otherwise state that GCC is build-only.\n"
        "  The pinned rust builder also has build-time gcc-12\n"
        "  (12.2.0-14+deb12u1), which is not in the runtime image.\n\n"
        "## Redistributed fixtures\n\n"
        "- `m03-successor`: GHSA-p6mc-m468-83gw / CVE-2020-8203 from "
        "github/advisory-database commit "
        "95c688698ee6767a611e157d7329d11f3e0a1f4b, CC-BY-4.0. The fixture `NOTICE` "
        "preserves attribution and revision. This is a successor baseline, not a "
        "byte reproduction of the unavailable historical OSV bytes.\n"
        "- `m05`: MAL-2025-48401 from ossf/malicious-packages commit "
        "2a305d40697e3ca24fa843ac17d6a30e1fbc242d, Apache-2.0 repository terms; "
        "SHA-256 `9b4a4607ab2ac558accc81b9e3d758b207983c847940f47f4a7cfefc26d47ac6`. "
        "No package payload is included.\n"
        "- `m02` and `m08`: synthetic fixtures, original work, licensed Apache-2.0 "
        "with the project. They contain no third-party code or payload.\n\n"
        "## License gaps\n\n"
        + (
            "None.\n"
            if not gaps
            else "The following crates declare licenses but have no license/notice\n"
            "text or AUTHORS licensing evidence at the exact upstream revision or\n"
            "in the crates.io archive. They are listed, not silently assigned.\n\n"
            + "".join(
                f"- {name} {version}: {license_expr}"
                + (f" ({repo})" if repo else "")
                + f" — {reason}\n"
                for name, version, license_expr, repo, reason in gaps
            )
        ),
        encoding="utf-8",
    )

    with (out.with_suffix(".csv")).open("w", newline="", encoding="utf-8") as fh:
        writer = csv.writer(fh, lineterminator="\n")
        writer.writerow(
            [
                "package",
                "version",
                "license",
                "upstream",
                "license_notice_files",
                "attribution_files",
                "files",
                "license_evidence",
                "elected_license",
            ]
        )
        for row in rows:
            writer.writerow(list(row))

    return rows, gaps


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--vendor", type=Path, default=Path("container/vendor"))
    ap.add_argument("--out", type=Path, default=Path("THIRD_PARTY_NOTICES.md"))
    ap.add_argument("--license-dir", type=Path, default=Path("container/licenses/third-party"))
    ap.add_argument(
        "--allow-gaps",
        action="store_true",
        help="write the bundle even when a crate has no license/notice text",
    )
    args = ap.parse_args()

    if not args.vendor.is_dir():
        raise SystemExit(f"missing vendor directory: {args.vendor}")

    args.license_dir.parent.mkdir(parents=True, exist_ok=True)
    recovered_root = args.license_dir.parent / "recovered"
    staging = Path(
        tempfile.mkdtemp(prefix=".nj-notices-", dir=str(args.license_dir.parent))
    )
    stage_out = staging / args.out.name
    stage_licenses = staging / "licenses"

    try:
        rows, gaps = build_bundle(args.vendor, recovered_root, stage_out, stage_licenses)
        stage_csv = stage_out.with_suffix(".csv")

        if gaps and not args.allow_gaps:
            print(
                f"ERROR: {len(gaps)} vendored crates lack required license/notice "
                "text or AUTHORS evidence; refusing to replace output. Re-run with "
                "--allow-gaps only for inspection.",
                file=sys.stderr,
            )
            for name, version, _license_expr, _repo, reason in gaps:
                print(f"  {name} {version}: {reason}", file=sys.stderr)
            return 2

        if not stage_out.is_file() or stage_out.stat().st_size == 0:
            raise SystemExit("ERROR: staged notices markdown is missing or empty")
        if not stage_csv.is_file() or stage_csv.stat().st_size == 0:
            raise SystemExit("ERROR: staged notices CSV is missing or empty")
        if not any(stage_licenses.rglob("*")):
            raise SystemExit("ERROR: staged license tree is empty")

        os.replace(stage_out, args.out)
        os.replace(stage_csv, args.out.with_suffix(".csv"))
        if args.license_dir.exists():
            shutil.rmtree(args.license_dir)
        os.replace(stage_licenses, args.license_dir)
    finally:
        shutil.rmtree(staging, ignore_errors=True)

    print(f"notices: {args.out}")
    print(f"csv: {args.out.with_suffix('.csv')}")
    print(f"license files: {args.license_dir}")
    print(f"crates: {len(rows)}; gaps: {len(gaps)}")
    if gaps:
        print("WARNING: gaps written only because --allow-gaps was supplied", file=sys.stderr)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
