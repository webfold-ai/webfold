#!/usr/bin/env python3
"""Threaded HTTPS static server for the SEO benchmark fixture sites (standard library only).

Behaviour is configured per site directory:
  _routes.json   {"/path": {"status": 301, "location": "/other"}}
                 {"/path": {"status": 200, "file": "other.html"}}
                 {"/path": {"status": 200, "file": "other.html", "ua_contains": "GPTBot"}}
                     a route with ua_contains applies only when the request's User-Agent carries
                     that text; without it the route applies to every request (Orca item 898)
                 {"/path": {"status": 500, "body": "boom", "content_type": "text/plain"}}
                 {"_fallback": {"status": 200, "file": "index.html"}}   (soft 404 when set)
  _headers.json  {"default": {"Header-Name": "value"}, "/path.html": {"Set-Cookie": ["a=b"]}}
Any unknown path is a 404 unless _fallback is set. Files whose names start with "_" are never served
directly. Text files have the token __BASE__ replaced by the live origin, so canonical, sitemap and
hreflang URLs point at the port the server actually bound. Route locations take the same tokens. Two
more tokens (Orca item 782): __HTTP_BASE__ is the plain-http base of the companion server run_bench.py
starts for the same directory (so an https-to-http redirect has a target that answers), and
__FRESH_DATE__ is the serve time minus two hours as a W3C datetime, so a news sitemap fixture can sit
inside the 48-hour window at any run date.

The server is HTTPS on 127.0.0.1 with a self-signed certificate created with openssl. Tools trust that
certificate through NODE_EXTRA_CA_CERTS; no tool is run with certificate verification disabled.

Usage:
  python3 serve.py <site_dir> [--port 0] [--log requests.jsonl]
"""
from __future__ import annotations

import gzip
import argparse
import json
import mimetypes
import posixpath
import ssl
import subprocess
import sys
import threading
import urllib.parse
from datetime import datetime, timedelta, timezone
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

HERE = Path(__file__).resolve().parent
CERT_DIR = HERE / ".certs"
BASE_TOKEN = b"__BASE__"
ORIGIN2_TOKEN = b"__ORIGIN2__"
HTTP_BASE_TOKEN = b"__HTTP_BASE__"
FRESH_DATE_TOKEN = b"__FRESH_DATE__"
TEXT_TYPES = ("text/", "application/json", "application/xml", "application/javascript",
              "application/manifest+json", "image/svg+xml")

EXTRA_TYPES = {
    ".webmanifest": "application/manifest+json",
    ".json": "application/json",
    ".txt": "text/plain; charset=utf-8",
    ".md": "text/markdown; charset=utf-8",
    ".svg": "image/svg+xml",
    ".png": "image/png",
    ".mp4": "video/mp4",
    ".html": "text/html; charset=utf-8",
    ".xml": "application/xml; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".js": "application/javascript; charset=utf-8",
}


LOOPBACK_HOSTS = ("127.0.0.1", "127.0.0.2")  # origin and the second (reference) origin
LEAF_SAN = "IP:127.0.0.1,IP:127.0.0.2,DNS:localhost"
LEAF_SAN_FILE = CERT_DIR / "leaf.san"


def ensure_cert() -> tuple[Path, Path]:
    """Create (once) a private CA and a server certificate for 127.0.0.1 and localhost.

    `cert.pem` is the CA certificate: it is what the tools are told to trust. The server presents
    `leaf.pem`, an end-entity certificate (CA:FALSE) signed by that CA. One self-signed certificate
    used for both roles is rejected by strict verifiers (webfold's rustls refuses a CA certificate
    presented as the server certificate), so the two roles are separate files.
    """
    CERT_DIR.mkdir(exist_ok=True)
    ca, ca_key = CERT_DIR / "cert.pem", CERT_DIR / "ca-key.pem"
    leaf, key = CERT_DIR / "leaf.pem", CERT_DIR / "key.pem"
    run = lambda *cmd: subprocess.run(list(cmd), check=True, capture_output=True)  # noqa: E731
    if not all(f.exists() for f in (ca, ca_key)):
        for stale in (ca, ca_key, leaf, key):
            stale.unlink(missing_ok=True)
        run("openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", str(ca_key),
            "-out", str(ca), "-days", "3650", "-subj", "/CN=seo-audit-bench test CA",
            "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign")
    # The leaf is re-issued whenever its subject alternative names change; the CA is kept, so the
    # tools' trust bundle (which holds the CA) does not change.
    if not (leaf.exists() and key.exists() and LEAF_SAN_FILE.exists()
            and LEAF_SAN_FILE.read_text(encoding="utf-8") == LEAF_SAN):
        for stale in (leaf, key):
            stale.unlink(missing_ok=True)
        csr, ext = CERT_DIR / "leaf.csr", CERT_DIR / "leaf.ext"
        ext.write_text("basicConstraints=critical,CA:FALSE\n"
                       "keyUsage=critical,digitalSignature,keyEncipherment\n"
                       "extendedKeyUsage=serverAuth\n"
                       f"subjectAltName={LEAF_SAN}\n", encoding="utf-8")
        run("openssl", "req", "-newkey", "rsa:2048", "-nodes", "-keyout", str(key),
            "-out", str(csr), "-subj", "/CN=127.0.0.1")
        run("openssl", "x509", "-req", "-in", str(csr), "-CA", str(ca), "-CAkey", str(ca_key),
            "-CAcreateserial", "-out", str(leaf), "-days", "825", "-extfile", str(ext))
        LEAF_SAN_FILE.write_text(LEAF_SAN, encoding="utf-8")
        csr.unlink(missing_ok=True)
        ext.unlink(missing_ok=True)
    return leaf, key


def _load_json(path: Path, default):
    if path.exists():
        return json.loads(path.read_text(encoding="utf-8"))
    return default


def _content_type(path: Path) -> str:
    ext = path.suffix.lower()
    if ext in EXTRA_TYPES:
        return EXTRA_TYPES[ext]
    return mimetypes.guess_type(str(path))[0] or "application/octet-stream"


def fresh_date() -> str:
    """The serve time minus two hours, as the W3C datetime a news sitemap's publication_date uses."""
    return (datetime.now(timezone.utc) - timedelta(hours=2)).strftime("%Y-%m-%dT%H:%M:%SZ")


class FixtureServer:
    """Serve one fixture directory on 127.0.0.1. Use start()/stop() or as a context manager."""

    def __init__(self, site_dir, port: int = 0, tls: bool = True, log_path=None, host: str = "127.0.0.1",
                 alt_base: str | None = None, http_base: str | None = None):
        """alt_base: the base URL of the second origin; every __ORIGIN2__ token in text responses is replaced by it.
        http_base: the plain-http base for __HTTP_BASE__; unset, the token is left as written."""
        if host not in LOOPBACK_HOSTS:
            raise ValueError(f"fixtures bind loopback addresses only: {host!r}")
        self.host = host
        self.alt_base = alt_base
        self.http_base = http_base
        self.site_dir = Path(site_dir).resolve()
        if not self.site_dir.is_dir():
            raise FileNotFoundError(f"fixture directory not found: {self.site_dir}")
        self.routes: dict = _load_json(self.site_dir / "_routes.json", {})
        self.headers_cfg: dict = _load_json(self.site_dir / "_headers.json", {})
        self._lock = threading.Lock()
        self.request_count = 0
        self.request_log: list[dict] = []
        self._log_path = Path(log_path) if log_path else None
        self.httpd = _QuietServer((host, port), _make_handler(self))
        self.httpd.daemon_threads = True
        self.scheme = "https" if tls else "http"
        if tls:
            cert, key = ensure_cert()
            # Some clients (squirrelscan) verify that the server sends the full chain and do not
            # build it from NODE_EXTRA_CA_CERTS: serve the leaf and its issuing CA together.
            chain = CERT_DIR / "chain.pem"
            ca_cert = CERT_DIR / "cert.pem"
            if not chain.exists() or chain.stat().st_mtime < cert.stat().st_mtime:
                chain.write_text(cert.read_text(encoding="utf-8") + ca_cert.read_text(encoding="utf-8"),
                                 encoding="utf-8")
            ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            ctx.load_cert_chain(str(chain), str(key))
            # Handshake happens in the handler thread, so one slow client cannot block accept().
            self.httpd.socket = ctx.wrap_socket(self.httpd.socket, server_side=True,
                                                do_handshake_on_connect=False)
        self.port = self.httpd.server_address[1]
        self.base = f"{self.scheme}://{self.host}:{self.port}"
        self._thread: threading.Thread | None = None

    # ----- lifecycle -------------------------------------------------------------------------
    def start(self) -> "FixtureServer":
        self._thread = threading.Thread(target=self.httpd.serve_forever, daemon=True)
        self._thread.start()
        return self

    def stop(self) -> None:
        self.httpd.shutdown()
        self.httpd.server_close()
        if self._thread:
            self._thread.join(timeout=5)

    def __enter__(self) -> "FixtureServer":
        return self.start()

    def __exit__(self, *exc) -> None:
        self.stop()

    # ----- request accounting ----------------------------------------------------------------
    def record(self, method: str, raw_path: str, status: int) -> None:
        entry = {"method": method, "path": raw_path, "status": status}
        with self._lock:
            self.request_count += 1
            self.request_log.append(entry)
            if self._log_path:
                with self._log_path.open("a", encoding="utf-8") as fh:
                    fh.write(json.dumps(entry) + "\n")

    def stats(self) -> dict:
        with self._lock:
            return {"requests": self.request_count}

    # ----- resolution ------------------------------------------------------------------------
    def _headers_for(self, path: str) -> dict:
        merged: dict = {}
        merged.update(self.headers_cfg.get("default", {}))
        merged.update(self.headers_cfg.get(path, {}))
        return merged

    def _file_for(self, path: str) -> Path | None:
        rel = path.lstrip("/")
        if rel == "":
            rel = "index.html"
        candidate = (self.site_dir / rel)
        if candidate.is_dir():
            candidate = candidate / "index.html"
        if not candidate.is_file():
            return None
        try:
            candidate.resolve().relative_to(self.site_dir)
        except ValueError:
            return None
        if candidate.name.startswith("_"):
            return None
        return candidate

    def resolve(self, path: str, user_agent: str = ""):
        """Return (status, headers: list[(name, value)], body: bytes) for a request path."""
        path = posixpath.normpath(urllib.parse.unquote(path or "/"))
        if not path.startswith("/"):
            path = "/" + path
        if path.endswith("/") and path != "/":
            path = path.rstrip("/")
        headers_map = self._headers_for(path)
        route = self.routes.get(path)
        if route is None and path == "/":
            route = self.routes.get("/index.html")
        # A route carrying ua_contains applies only to requests whose user agent carries that
        # text; a request it does not match falls through to the plain file, as before.
        if isinstance(route, dict) and "ua_contains" in route:
            if route["ua_contains"].lower() not in (user_agent or "").lower():
                route = None
        if route is not None:
            return self._route_response(path, route, headers_map)
        f = self._file_for(path)
        if f is None and path != "/":
            f = self._file_for(path + "/index.html") if not path.endswith(".html") else None
        if f is not None:
            return 200, self._pairs(headers_map, _content_type(f)), self._substitute(f, f.read_bytes(), _content_type(f))
        fallback = self.routes.get("_fallback")
        if fallback is not None:
            return self._route_response(path, fallback, headers_map)
        body = b"<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Not found</title></head><body><h1>Not found</h1></body></html>"
        return 404, self._pairs(headers_map, "text/html; charset=utf-8"), body

    def _route_response(self, path: str, route: dict, headers_map: dict):
        status = int(route.get("status", 200))
        ctype = route.get("content_type", "text/html; charset=utf-8")
        extra = [("Location", self._sub_str(route["location"]))] if "location" in route else []
        if "file" in route:
            f = self.site_dir / route["file"]
            ctype = _content_type(f)
            body = self._substitute(f, f.read_bytes(), ctype)
        elif "body" in route:
            body = self._sub_str(route["body"]).encode("utf-8")
            body = body if "location" not in route else b""
        else:
            body = b"" if "location" in route else b"<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Status</title></head><body><p>Status page</p></body></html>"
        pairs = self._pairs(headers_map, ctype) + extra
        return status, pairs, body

    def _sub_str(self, s: str) -> str:
        s = s.replace("__BASE__", self.base)
        if self.alt_base is not None:
            s = s.replace("__ORIGIN2__", self.alt_base)
        if self.http_base is not None:
            s = s.replace("__HTTP_BASE__", self.http_base)
        if "__FRESH_DATE__" in s:
            s = s.replace("__FRESH_DATE__", fresh_date())
        return s

    def _substitute(self, f: Path, data: bytes, ctype: str) -> bytes:
        if any(ctype.startswith(t) for t in TEXT_TYPES):
            if BASE_TOKEN in data:
                data = data.replace(BASE_TOKEN, self.base.encode("utf-8"))
            if self.alt_base is not None and ORIGIN2_TOKEN in data:
                data = data.replace(ORIGIN2_TOKEN, self.alt_base.encode("utf-8"))
            if self.http_base is not None and HTTP_BASE_TOKEN in data:
                data = data.replace(HTTP_BASE_TOKEN, self.http_base.encode("utf-8"))
            if FRESH_DATE_TOKEN in data:
                data = data.replace(FRESH_DATE_TOKEN, fresh_date().encode("utf-8"))
        return data

    @staticmethod
    def _pairs(headers_map: dict, ctype: str) -> list:
        pairs = [("Content-Type", ctype)]
        for name, value in headers_map.items():
            values = value if isinstance(value, list) else [value]
            for v in values:
                pairs.append((name, str(v)))
        return pairs


class _QuietServer(ThreadingHTTPServer):
    """Clients that probe with plain http on the TLS port are ignored instead of logged."""

    def handle_error(self, request, client_address):
        return


def _make_handler(fixture: FixtureServer):
    class Handler(BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.0"
        server_version = "FixtureServer/1.0"

        def log_message(self, fmt, *args):  # keep the console quiet
            return

        def send_header(self, keyword, value):
            # Do not disclose the server software or the clock; fixtures are clean pages.
            if keyword.lower() in ("server", "date"):
                return
            super().send_header(keyword, value)

        def do_GET(self):
            self._serve(send_body=True)

        def do_HEAD(self):
            self._serve(send_body=False)

        def _serve(self, send_body: bool):
            if hasattr(self.connection, "do_handshake"):
                try:
                    self.connection.do_handshake()
                except (ssl.SSLError, OSError):
                    return
            path = urllib.parse.urlsplit(self.path).path
            status, pairs, body = fixture.resolve(path, self.headers.get("User-Agent") or "")
            fixture.record(self.command, self.path, status)
            if "gzip" in (self.headers.get("Accept-Encoding") or "").lower() and body:
                ctype = next((v for k, v in pairs if k.lower() == "content-type"), "")
                if any(ctype.startswith(t) for t in TEXT_TYPES):
                    body = gzip.compress(body, mtime=0)
                    pairs = [(k, v) for k, v in pairs if k.lower() != "vary"]
                    pairs += [("Content-Encoding", "gzip"), ("Vary", "Accept-Encoding")]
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
            except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
                return

    return Handler


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("site_dir")
    ap.add_argument("--port", type=int, default=0)
    ap.add_argument("--log", default=None, help="append one JSON line per request to this file")
    ap.add_argument("--http", action="store_true", help="serve plain http (not used by the benchmark)")
    args = ap.parse_args(argv)
    srv = FixtureServer(args.site_dir, port=args.port, tls=not args.http, log_path=args.log)
    print(srv.base, flush=True)
    try:
        srv.httpd.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        srv.httpd.server_close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
