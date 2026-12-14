"""Smoke test Vite output with the unchanged Axum security headers."""

import functools
from html.parser import HTMLParser
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import re
import shutil
import subprocess
import threading
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parents[2]
DIST = ROOT / "frontend/dist"
EXPECTED_CSP = "default-src 'self'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'"


class Assets(HTMLParser):
    def __init__(self):
        super().__init__()
        self.paths = set()

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        assert not any(key == "style" or key.startswith("on") for key in attrs), tag
        assert tag != "style", "Inline stylesheet"
        if tag in ("script", "img"):
            assert attrs.get("src"), f"Missing local source on {tag}"
            self.check_path(attrs["src"])
        if tag == "link":
            self.check_path(attrs["href"])

    def check_path(self, value):
        url = urlsplit(value)
        assert not (url.scheme or url.netloc or url.query or url.fragment), value
        assert re.fullmatch(r"/assets/[a-zA-Z0-9_-]+\.(js|css|png)", url.path), value
        assert (DIST / url.path.lstrip("/")).is_file(), value
        self.paths.add(url.path)


class Handler(SimpleHTTPRequestHandler):
    extensions_map = {
        **SimpleHTTPRequestHandler.extensions_map,
        ".js": "text/javascript; charset=utf-8",
        ".css": "text/css; charset=utf-8",
        ".png": "image/png",
    }

    def end_headers(self):
        self.send_header("Content-Security-Policy", EXPECTED_CSP)
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Referrer-Policy", "no-referrer")
        super().end_headers()


def main():
    assert f'"{EXPECTED_CSP}"' in (ROOT / "crates/nightjar-service/src/ui.rs").read_text()
    page = Assets()
    page.feed((DIST / "index.html").read_text())
    css = [DIST / path.lstrip("/") for path in page.paths if path.endswith(".css")]
    assert len(css) == 1 and ".m-0" in css[0].read_text(), "Missing Tailwind output"
    assert "data:" not in css[0].read_text(), "Inline CSS asset"
    chrome = next(
        (path for name in ("google-chrome", "chromium", "chromium-browser")
         if (path := shutil.which(name))),
        None,
    )
    if not chrome:
        raise SystemExit("Chrome or Chromium is required for the CSP smoke test")

    handler = functools.partial(Handler, directory=DIST)
    with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            result = subprocess.run(
                [chrome, "--headless", "--no-sandbox", "--enable-logging=stderr",
                 "--virtual-time-budget=2000", "--dump-dom",
                 f"http://127.0.0.1:{server.server_port}/"],
                capture_output=True, text=True, timeout=30, check=True,
            )
        finally:
            server.shutdown()
            thread.join()

    assert "Nightjar frontend preview" in result.stdout, "React shell did not mount"
    assert "Content Security Policy" not in result.stderr, result.stderr
    rendered = Assets()
    rendered.feed(result.stdout)
    assert any(path.endswith(".png") for path in rendered.paths), "Missing local logo"
    print("PASS built React shell, local assets, Tailwind and baseline CSP")


if __name__ == "__main__":
    main()
