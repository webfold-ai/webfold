"""Serve one fixture site on loopback for the Lighthouse benchmark (standard library only).

`serve_site(site_dir)` starts the sibling benchmark's FixtureServer (routes, headers, __BASE__, 404s, gzip)
and changes only its request handler, so every site behaves as before unless it opts into one of these:

  <site>/_delays.json    {"/path": ms}   the response to that path is held back by ms milliseconds
  <site>/_options.json   {"gzip": false} text responses are not content-encoded, even when the client
                                         sends Accept-Encoding: gzip (the default: gzip for text, as before)
  <site>/third-party/    a second origin: served by a second FixtureServer on another loopback port, with its
                         own _headers.json, _routes.json and _delays.json. The page refers to it as __ORIGIN2__.

__ORIGIN2__ is replaced by that second origin in text responses of the main origin, as __BASE__ already is.
Both servers bind 127.0.0.1 and speak plain HTTP; no certificate or verification setting is involved.
"""
from __future__ import annotations

import gzip
import json
import sys
import time
import urllib.parse
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
SIBLING = BENCH_DIR.parent / "seo-audit-bench"
sys.path.append(str(SIBLING))  # appended, as in run_bench.py

from serve import FixtureServer, TEXT_TYPES  # noqa: E402  (sibling benchmark, reused by import)

ORIGIN2_TOKEN = b"__ORIGIN2__"
THIRD_PARTY_DIR = "third-party"


def _load_json(path: Path, default):
    if path.exists():
        return json.loads(path.read_text(encoding="utf-8"))
    return default


def _make_handler(fx: FixtureServer, origin2: str | None, delays: dict, gzip_on: bool):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.0"
        server_version = "FixtureServer/1.0"

        def log_message(self, fmt, *args):  # keep the console quiet
            return

        def send_header(self, keyword, value):
            # Same as the sibling: no server software or clock is disclosed.
            if keyword.lower() in ("server", "date"):
                return
            super().send_header(keyword, value)

        def do_GET(self):
            self._serve(send_body=True)

        def do_HEAD(self):
            self._serve(send_body=False)

        def _serve(self, send_body: bool):
            path = urllib.parse.urlsplit(self.path).path
            hold = delays.get(path)
            if hold:
                time.sleep(float(hold) / 1000.0)
            status, pairs, body = fx.resolve(path)
            fx.record(self.command, self.path, status)
            ctype = next((v for k, v in pairs if k.lower() == "content-type"), "")
            is_text = any(ctype.startswith(t) for t in TEXT_TYPES)
            if origin2 and is_text and ORIGIN2_TOKEN in body:
                body = body.replace(ORIGIN2_TOKEN, origin2.encode("utf-8"))
            if (gzip_on and is_text and body and "gzip" in (self.headers.get("Accept-Encoding") or "").lower()):
                body = gzip.compress(body, mtime=0)
                pairs = [(k, v) for k, v in pairs if k.lower() != "vary"] + [("Content-Encoding", "gzip"),
                                                                             ("Vary", "Accept-Encoding")]
            try:
                self.send_response(status)
                for name, value in pairs:
                    if name.lower() != "content-length":
                        self.send_header(name, value)
                self.send_header("Content-Length", str(len(body)))
                self.send_header("Connection", "close")
                self.end_headers()
                if send_body and self.command != "HEAD":
                    self.wfile.write(body)
            except (BrokenPipeError, ConnectionResetError):
                return

    return Handler


class SiteServer:
    """The main origin of one site, and its second origin when the site has a third-party/ directory."""

    def __init__(self, site_dir) -> None:
        self.site_dir = Path(site_dir).resolve()
        self.main = FixtureServer(self.site_dir, port=0, tls=False)
        third_dir = self.site_dir / THIRD_PARTY_DIR
        self.third = FixtureServer(third_dir, port=0, tls=False) if third_dir.is_dir() else None
        self.base = self.main.base
        self.origin2 = self.third.base if self.third else None
        self._main_cfg = self._config(self.site_dir)
        self._third_cfg = self._config(third_dir) if self.third else None

    @staticmethod
    def _config(directory: Path) -> tuple[dict, bool]:
        delays = {k: int(v) for k, v in _load_json(directory / "_delays.json", {}).items()}
        gzip_on = bool(_load_json(directory / "_options.json", {}).get("gzip", True))
        return delays, gzip_on

    def start(self) -> "SiteServer":
        delays, gzip_on = self._main_cfg
        self.main.httpd.RequestHandlerClass = _make_handler(self.main, self.origin2, delays, gzip_on)
        self.main.start()
        if self.third:
            delays, gzip_on = self._third_cfg
            self.third.httpd.RequestHandlerClass = _make_handler(self.third, None, delays, gzip_on)
            self.third.start()
        return self

    def stop(self) -> None:
        self.main.stop()
        if self.third:
            self.third.stop()

    def mark(self) -> tuple[int, int]:
        """Current request-log lengths, to slice out the requests of one run with served_since()."""
        return len(self.main.request_log), len(self.third.request_log) if self.third else 0

    def served_since(self, mark: tuple[int, int]) -> list[dict]:
        out = [{"origin": "main", "path": e["path"], "status": e["status"]}
               for e in self.main.request_log[mark[0]:]]
        if self.third:
            out += [{"origin": "second", "path": e["path"], "status": e["status"]}
                    for e in self.third.request_log[mark[1]:]]
        return out


@contextmanager
def serve_site(site_dir):
    srv = SiteServer(site_dir).start()
    try:
        yield srv
    finally:
        srv.stop()
