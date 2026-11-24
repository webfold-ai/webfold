#!/usr/bin/env python3
"""Step through a CDP session against a URL, printing every response verbatim.
Used to isolate exactly where/why an engine's navigation fails.

Usage: python3 diag_cdp.py <ws_endpoint> <url>
"""
import json, sys, time
import websocket

endpoint = sys.argv[1]
url = sys.argv[2]

ws = websocket.create_connection(endpoint, timeout=10)
mid = 0


def call(method, params=None, session=None, timeout=8):
    global mid
    mid += 1
    payload = {"id": mid, "method": method, "params": params or {}}
    if session:
        payload["sessionId"] = session
    ws.send(json.dumps(payload))
    deadline = time.time() + timeout
    while time.time() < deadline:
        raw = ws.recv()
        data = json.loads(raw)
        if data.get("id") == mid:
            return data
    return None


r = call("Target.createTarget", {"url": "about:blank"})
print("createTarget ->", json.dumps(r))
target_id = r["result"]["targetId"]

r = call("Target.attachToTarget", {"targetId": target_id, "flatten": True})
print("attachToTarget ->", json.dumps(r))
session = r["result"]["sessionId"]

r = call("Page.enable", session=session)
print("Page.enable ->", json.dumps(r))
r = call("Runtime.enable", session=session)
print("Runtime.enable ->", json.dumps(r))

r = call("Page.navigate", {"url": url}, session=session)
print("Page.navigate ->", json.dumps(r))

for probe in ["document.readyState", "document.title", "typeof window.__FP__", "location.href"]:
    time.sleep(0.5)
    r = call("Runtime.evaluate", {"expression": probe, "returnByValue": True}, session=session)
    print(f"eval({probe!r}) ->", json.dumps(r))

ws.close()
