#!/usr/bin/env python3
"""Drive a CDP endpoint (real Chromium, webfold's own CDP server, etc.) to the
local probe page and read back window.__FP__ via Runtime.evaluate.

This is a MEASURED probe: it does not guess what a page can observe, it asks
the actual engine and records the answer.

Usage:
  python3 cdp_probe.py <cdp_http_base_url_or_ws_url> <probe_page_url> <label>

Examples:
  python3 cdp_probe.py http://127.0.0.1:9333 http://127.0.0.1:8930/?label=chromium chromium
  python3 cdp_probe.py ws://127.0.0.1:9222/devtools/browser/xxxx http://127.0.0.1:8930/?label=webfold webfold
"""
import json
import sys
import time
from pathlib import Path

import requests
import websocket

RESULTS_DIR = Path(__file__).parent / "results"
RESULTS_DIR.mkdir(exist_ok=True)


def resolve_browser_ws(endpoint: str) -> str:
    if endpoint.startswith("ws://") or endpoint.startswith("wss://"):
        return endpoint
    r = requests.get(endpoint.rstrip("/") + "/json/version", timeout=5)
    r.raise_for_status()
    return r.json()["webSocketDebuggerUrl"]


def open_new_tab(browser_ws_url: str, target_url: str, timeout_s: float = 10.0) -> str:
    """Uses Target.createTarget over the browser-level ws, returns the target id.

    Some CDP servers emit lifecycle events (e.g. Target.targetCreated) before
    the response to the command that triggered them, so the first frame off
    the wire may not be the id-matched reply — skip anything without a
    matching "id".
    """
    ws = websocket.create_connection(browser_ws_url, timeout=timeout_s)
    msg_id = 1
    ws.send(json.dumps({"id": msg_id, "method": "Target.createTarget", "params": {"url": "about:blank"}}))
    deadline = time.time() + timeout_s
    resp = None
    while time.time() < deadline:
        data = json.loads(ws.recv())
        if data.get("id") == msg_id:
            resp = data
            break
    ws.close()
    if resp is None:
        raise TimeoutError("Target.createTarget: no id-matched response before timeout")
    if "error" in resp:
        raise RuntimeError(f"Target.createTarget error: {resp['error']}")
    return resp["result"]["targetId"]


def run(cdp_endpoint: str, page_url: str, label: str, timeout_s: float = 15.0):
    browser_ws = resolve_browser_ws(cdp_endpoint)
    target_id = open_new_tab(browser_ws, page_url)

    ws = websocket.create_connection(browser_ws, timeout=timeout_s)
    mid = 0

    def call(method, params=None):
        nonlocal mid
        mid += 1
        ws.send(json.dumps({"id": mid, "method": method, "params": params or {}}))
        deadline = time.time() + timeout_s
        while time.time() < deadline:
            data = json.loads(ws.recv())
            if data.get("id") == mid:
                return data
        raise TimeoutError(method)

    attach = call("Target.attachToTarget", {"targetId": target_id, "flatten": True})
    session_id = attach["result"]["sessionId"]

    def call_session(method, params=None):
        nonlocal mid
        mid += 1
        ws.send(json.dumps({"id": mid, "method": method, "params": params or {}, "sessionId": session_id}))
        deadline = time.time() + timeout_s
        while time.time() < deadline:
            raw = ws.recv()
            data = json.loads(raw)
            if data.get("id") == mid and data.get("sessionId") == session_id:
                return data
        raise TimeoutError(f"CDP call {method} timed out")

    call_session("Page.enable")
    call_session("Runtime.enable")
    call_session("Page.navigate", {"url": page_url})

    deadline = time.time() + timeout_s
    fp = None
    last_err = None
    while time.time() < deadline:
        time.sleep(0.3)
        try:
            r = call_session("Runtime.evaluate", {"expression": "window.__FP__ ? JSON.stringify(window.__FP__) : null", "returnByValue": True})
            val = r.get("result", {}).get("result", {}).get("value")
            if val:
                fp = json.loads(val)
                break
        except Exception as e:
            last_err = str(e)
            continue

    ws.close()

    if fp is None:
        result = {"label": label, "status": "NO_RESULT", "last_err": last_err, "cdp_endpoint": cdp_endpoint}
    else:
        result = {"label": label, "status": "OK", "fingerprint": fp}

    out = RESULTS_DIR / f"{label}.cdp.json"
    out.write_text(json.dumps(result, indent=2, default=str))
    print(json.dumps(result, indent=2, default=str))
    return result


if __name__ == "__main__":
    if len(sys.argv) < 4:
        print(__doc__)
        sys.exit(1)
    run(sys.argv[1], sys.argv[2], sys.argv[3])
