#!/usr/bin/env python3
"""Check local inline links and heading anchors in Nightjar Markdown files."""

import argparse
from pathlib import Path
import re
import tempfile
from urllib.parse import unquote, urlsplit


LINK = re.compile(r'(?<!\\)\[[^\]\n]*\]\((<[^>\n]+>|[^()\s]+)\)')
HEADING = re.compile(r"^ {0,3}#{1,6}\s+(.+?)(?:\s+#+)?$")
FENCE = re.compile(r"^ {0,3}([~]{3,}|\x60{3,})(.*)$")
INLINE_CODE = re.compile(r"(\x60+).*?\1")


def markdown_lines(path):
    fence = ""
    for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
        marker = FENCE.match(line)
        if fence:
            if marker and marker[1].startswith(fence) and not marker[2].strip():
                fence = ""
            continue
        if marker:
            fence = marker[1]
            continue
        yield number, line


def anchors(lines):
    used = set()
    for _, line in lines:
        heading = HEADING.match(line)
        if heading:
            title = re.sub(r"[^\w\s-]", "", heading[1].lower())
            base = re.sub(r"\s", "-", title.strip())
            slug = base
            suffix = 1
            while slug in used:
                slug = f"{base}-{suffix}"
                suffix += 1
            used.add(slug)
    return used


def check(root):
    paths = [*root.glob("*.md"), *root.glob("docs/**/*.md")]
    documents = {path: list(markdown_lines(path)) for path in sorted(paths)}
    headings = {path: anchors(lines) for path, lines in documents.items()}
    errors = []

    for path, lines in documents.items():
        for number, line in lines:
            for match in LINK.finditer(INLINE_CODE.sub("", line)):
                address = urlsplit(match[1].strip("<>"))
                if address.scheme or address.netloc:
                    continue
                target = (path.parent / unquote(address.path)).resolve() if address.path else path
                location = f"{path.relative_to(root)}:{number}"
                if target != root and not target.is_relative_to(root):
                    errors.append(f"{location}: link leaves repository: {match[1]}")
                elif not target.exists():
                    errors.append(f"{location}: missing target: {match[1]}")
                elif address.fragment and target.suffix.lower() == ".md":
                    if target not in headings:
                        headings[target] = anchors(markdown_lines(target))
                    if unquote(address.fragment) not in headings[target]:
                        errors.append(f"{location}: missing anchor: {match[1]}")

    return len(documents), errors


def self_test():
    with tempfile.TemporaryDirectory() as directory:
        root = Path(directory)
        (root / "target.md").write_text("# Same title\n## Same title\n", encoding="utf-8")
        (root / "README.md").write_text(
            "[ok](target.md#same-title-1)\n"
            "[file](missing.md)\n"
            "[anchor](target.md#missing)\n"
            "[external](https://example.com/page)\n"
            "[escape](../outside.md)\n"
            "~~~md\n[ignored](missing.md)\n~~~\n",
            encoding="utf-8",
        )
        count, errors = check(root)
        expected = [
            "README.md:2: missing target: missing.md",
            "README.md:3: missing anchor: target.md#missing",
            "README.md:5: link leaves repository: ../outside.md",
        ]
        if count != 2 or errors != expected:
            raise AssertionError((count, errors))
    print("Markdown link checker self-test passed")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
        return 0

    count, errors = check(Path(__file__).resolve().parents[1])
    for error in errors:
        print(error)
    print(f"Checked {count} Markdown files, {len(errors)} errors")
    return bool(errors)


if __name__ == "__main__":
    raise SystemExit(main())
