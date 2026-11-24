#!/usr/bin/env python3
"""Runs the three engine_isolation/*.html pages through webfold's own CDP
server (both with and without --stealth) and records the raw CDP responses.

This isolates exactly which JS construct breaks webfold's `lift` interpreter:
  no_webdriver.html      -- literal `document.title = "..."` assignment only
  read_webdriver.html    -- `document.title = "literal" + navigator.webdriver`
  define_webdriver.html  -- `Object.defineProperty(navigator, 'webdriver', ...)`
                            (the exact construct all 12 StealthFlag spoofs in
                            webfold's stealth.rs use)

Usage: python3 run_engine_isolation.py <file_server_base_url> <webfold_stealth_ws> <webfold_nostealth_ws>
Example:
  python3 run_engine_isolation.py http://127.0.0.1:8932 ws://127.0.0.1:9224 ws://127.0.0.1:9225
"""
import json
import sys
import time
from pathlib import Path

import websocket

RESULTS_DIR = Path(__file__).parent / "results"
RESULTS_DIR.mkdir(exist_ok=True)

PAGES = ["no_webdriver.html", "read_webdriver.html", "define_webdriver.html"]


def navigate_and_check(ws_endpoint: str, page_url: str, timeout=8.0):
    ws = websocket.create_connection(ws_endpoint, timeout=timeout)
    mid = 0

    def call(method, params=None, session=None):
        nonlocal mid
        mid += 1
        payload = {"id": mid, "method": method, "params": params or {}}
        if session:
            payload["sessionId"] = session
        ws.send(json.dumps(payload))
        deadline = time.time() + timeout
        while time.time() < deadline:
            data = json.loads(ws.recv())
            if data.get("id") == mid:
                return data
        raise TimeoutError(method)

    target = call("Target.createTarget", {"url": "about:blank"})["result"]["targetId"]
    session = call("Target.attachToTarget", {"targetId": target, "flatten": True})["result"]["sessionId"]
    call("Page.enable", session=session)
    call("Runtime.enable", session=session)
    nav = call("Page.navigate", {"url": page_url}, session=session)
    time.sleep(0.4)
    title = call("Runtime.evaluate", {"expression": "document.title", "returnByValue": True}, session=session)
    ws.close()
    return {"navigate": nav, "title_after": title}


def main():
    if len(sys.argv) < 4:
        print(__doc__)
        sys.exit(1)
    file_base, stealth_ws, nostealth_ws = sys.argv[1], sys.argv[2], sys.argv[3]
    out = {}
    for page in PAGES:
        url = f"{file_base.rstrip('/')}/{page}"
        out[page] = {
            "webfold_stealth": navigate_and_check(stealth_ws, url),
            "webfold_nostealth": navigate_and_check(nostealth_ws, url),
        }
        print(f"{page}: stealth navigate error={out[page]['webfold_stealth']['navigate'].get('error')}, "
              f"nostealth navigate error={out[page]['webfold_nostealth']['navigate'].get('error')}")
    (RESULTS_DIR / "engine_isolation.json").write_text(json.dumps(out, indent=2))
    print(f"wrote {RESULTS_DIR / 'engine_isolation.json'}")


if __name__ == "__main__":
    main()
