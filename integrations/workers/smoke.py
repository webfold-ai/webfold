#!/usr/bin/env python3
"""Finite local workerd probes. Uses only disposable local test credentials."""
import json
import urllib.error
import urllib.request

BASE = "http://127.0.0.1:8798"
rows = []


def probe(path, expected_status, body=None, auth=True, contains=None):
    req = urllib.request.Request(BASE + path, data=body,
        headers={"x-webfold-key": "local-test-only"} if auth else {})
    try:
        response = urllib.request.urlopen(req, timeout=30)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        text = response.read().decode()
        status = response.status if hasattr(response, "status") else response.code
    assert status == expected_status, (path, status, text)
    if contains:
        assert contains in text, (path, text)
    rows.append({"path": path, "status": status, "body": text})


probe("/health", 401, auth=False)
probe("/health", 200, contains="workers-rs")
probe("/convert", 200, b"<h1>Workers</h1><p>Real extraction.</p>", contains="# Workers")
probe("/evaluate", 200, b"1 + 2", contains="Num(3)")
probe("/fetch", 502, b"https://other.invalid/", contains="outside FETCH_ORIGIN")
probe("/v1/computers", 503, contains="binding is not configured")
probe("/convert", 413, b"x" * (512 * 1024 + 1))
probe("/fetch", 200, b"https://example.com/", contains="documentation examples")
print(json.dumps({"runtime": "local wrangler/workerd", "passed": len(rows), "rows": rows}, indent=2))
