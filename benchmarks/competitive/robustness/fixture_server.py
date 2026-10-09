#!/usr/bin/env python3
"""Loopback-only fault fixture for Webfold CDP robustness tests."""
from __future__ import annotations
import argparse
import json
import threading
import time
from collections import deque
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlparse

CASES = {
    "ok": {"status": 200, "marker": "WEBFOLD-FIXTURE-OK"},
    "redirect": {"status": 200, "marker": "WEBFOLD-FIXTURE-REDIRECT"},
    "slow": {"status": 200, "marker": "WEBFOLD-FIXTURE-SLOW"},
    "malformed": {"status": 200, "marker": "WEBFOLD-FIXTURE-MALFORMED"},
    "rate429": {"status": 429, "marker": "WEBFOLD-FIXTURE-429"},
    "unavailable503": {"status": 503, "marker": "WEBFOLD-FIXTURE-503"},
    "truncated": {"status": 200, "marker": "WEBFOLD-FIXTURE-TRUNCATED"},
}
HITS = {name: deque(maxlen=256) for name in CASES}
LOCK = threading.Lock()

def record(case, status, token):
    with LOCK:
        HITS[case].append({"utc": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()), "status": status, "token": token})

def html(case):
    marker = CASES[case]["marker"]
    return ("<!doctype html><html><head><title>Webfold fixture</title></head>"
            f"<body><main id=\"marker\">{marker}</main><p>case={case}</p></body></html>").encode()

class FixtureHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    def log_message(self, fmt, *args):
        return
    def _json(self, payload, status=200):
        data = json.dumps(payload, sort_keys=True).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
    def do_GET(self):
        parsed = urlparse(self.path)
        path = parsed.path
        token = parsed.query
        if path == "/healthz":
            self._json({"ok": True, "cases": sorted(CASES)})
            return
        if path.startswith("/audit/"):
            case = path.rsplit("/", 1)[-1]
            if case not in CASES:
                self._json({"error": "unknown case"}, 404)
                return
            with LOCK:
                latest = next((item for item in reversed(HITS[case]) if item["token"] == token), None)
                hits = len(HITS[case])
            self._json({"case": case, "expected_status": CASES[case]["status"], "latest": latest, "hits": hits})
            return
        case = path.lstrip("/") or "ok"
        if case == "redirect-final":
            record("redirect", 200, token)
            body = html("redirect")
            self.send_response(200)
            self.send_header("Content-Type", "text/html; charset=utf-8")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        if case not in CASES:
            self._json({"error": "unknown fixture path", "cases": sorted(CASES)}, 404)
            return
        if case == "redirect":
            record(case, 302, token)
            self.send_response(302)
            self.send_header("Location", "/redirect-final" + ("?" + token if token else ""))
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if case == "slow":
            time.sleep(0.350)
        status = CASES[case]["status"]
        record(case, status, token)
        if case == "truncated":
            partial = b"<html><body><main id=\"marker\">WEBFOLD-FIXTURE-TRUNCATED"
            self.connection.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 4096\r\nConnection: close\r\n\r\n" + partial)
            self.close_connection = True
            return
        body = b"<html><body><main id=marker>WEBFOLD-FIXTURE-MALFORMED</main><broken>unterminated" if case == "malformed" else html(case)
        self.send_response(status)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--ready-file", type=Path, required=True)
    args = parser.parse_args()
    server = ThreadingHTTPServer((args.host, args.port), FixtureHandler)
    args.ready_file.parent.mkdir(parents=True, exist_ok=True)
    args.ready_file.write_text(str(server.server_port), encoding="utf-8")
    try:
        server.serve_forever(poll_interval=0.2)
    finally:
        server.server_close()
if __name__ == "__main__":
    main()
