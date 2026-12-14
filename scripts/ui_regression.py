#!/usr/bin/env python3
"""Run the deterministic browser coverage regression against the served static UI.

Requires a Chrome/Chromium binary. Starts a temporary static server for the repo,
opens tests/ui/coverage-regression.html, and fails unless the page reports PASS.
"""

import functools
import html
import http.server
import pathlib
import re
import shutil
import subprocess
import sys
import threading

ROOT = pathlib.Path(__file__).resolve().parents[1]
PAGE = "/tests/ui/coverage-regression.html"
RESULT_RE = re.compile(r'<pre id="ui-result">(.*?)</pre>', re.S)


def find_browser():
    for name in ("google-chrome", "chromium", "chromium-browser"):
        path = shutil.which(name)
        if path:
            return path
    return None


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True


def main():
    browser = find_browser()
    if not browser:
        print("SKIP: no Chrome/Chromium binary found", file=sys.stderr)
        return 2

    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(ROOT))
    server = Server(("127.0.0.1", 0), handler)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    url = f"http://127.0.0.1:{server.server_address[1]}{PAGE}"
    try:
        result = subprocess.run(
            [
                browser,
                "--headless=new",
                "--no-sandbox",
                "--disable-gpu",
                "--virtual-time-budget=5000",
                "--dump-dom",
                url,
            ],
            capture_output=True,
            text=True,
            timeout=30,
            check=False,
        )
    finally:
        server.shutdown()
        server.server_close()

    if result.returncode != 0:
        print(result.stdout)
        print(result.stderr, file=sys.stderr)
        print("FAIL: browser exited non-zero", file=sys.stderr)
        return 1

    match = RESULT_RE.search(result.stdout)
    if not match:
        print("FAIL: ui-result element not found in DOM dump", file=sys.stderr)
        print(result.stdout[-4000:], file=sys.stderr)
        return 1

    outcome = html.unescape(match.group(1)).strip()
    print(outcome)
    return 0 if outcome.startswith("PASS") else 1


if __name__ == "__main__":
    raise SystemExit(main())