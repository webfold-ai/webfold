#!/usr/bin/env python3
"""Minimal CDP client for the webfold engine's own CDP server.

usage: wf-shot.py <ws-endpoint> <url> <out-png> [viewportW viewportH]
"""
import base64
import json
import sys
import threading
import time

import websocket

ws_ep, url, out = sys.argv[1], sys.argv[2], sys.argv[3]
vw = int(sys.argv[4]) if len(sys.argv) > 4 else 1200
vh = int(sys.argv[5]) if len(sys.argv) > 5 else 800

ws = websocket.create_connection(ws_ep, timeout=20)
next_id = 0
pending = {}
waiters = []
lock = threading.Lock()


def send(method, params=None, session_id=None):
    global next_id
    with lock:
        next_id += 1
        i = next_id
    msg = {"id": i, "method": method, "params": params or {}}
    if session_id:
        msg["sessionId"] = session_id
    with lock:
        pending[i] = None
    ws.send(json.dumps(msg))
    return i


def pump_until(ids=(), event=None, timeout=20):
    """Read messages until every id has a reply and, if given, the event fired."""
    ids = set(ids)
    results = {}
    ev = None
    deadline = time.time() + timeout
    while (ids and ids - results.keys()) or (event and ev is None):
        if time.time() > deadline:
            raise TimeoutError(f"timeout waiting for ids={ids} event={event}")
        raw = ws.recv()
        msg = json.loads(raw)
        if "id" in msg and msg["id"] in ids:
            if "error" in msg:
                raise RuntimeError(msg["error"].get("message", str(msg["error"])))
            results[msg["id"]] = msg.get("result", {})
        elif "method" in msg and msg["method"] == event:
            ev = msg.get("params", {})
    return results, ev


def call(method, params=None, session_id=None, timeout=20):
    i = send(method, params, session_id)
    results, _ = pump_until(ids=[i], timeout=timeout)
    return results[i]


t = call("Target.createTarget", {"url": "about:blank"})
target = t["targetId"]
s = call("Target.attachToTarget", {"targetId": target, "flatten": True})
sid = s["sessionId"]
call("Page.enable", {}, sid)
call("Runtime.enable", {}, sid)
call("Emulation.setDeviceMetricsOverride", {"width": vw, "height": vh, "deviceScaleFactor": 1, "mobile": False}, sid)
nav = send("Page.navigate", {"url": url}, sid)
pump_until(ids=[nav], event="Page.loadEventFired", timeout=15)
time.sleep(1.5)
probe_js = """JSON.stringify({
  sheets: document.styleSheets.length,
  links: [...document.querySelectorAll('link[rel~="stylesheet"]')].map(l => l.href),
  heroBg: getComputedStyle(document.querySelector('.hero') || document.body).backgroundColor,
  heroColor: getComputedStyle(document.querySelector('.hero') || document.body).color,
  h1Size: document.querySelector('h1') ? getComputedStyle(document.querySelector('h1')).fontSize : null,
  resources: performance.getEntriesByType('resource').map(r => r.name)
})"""
r = call("Runtime.evaluate", {"expression": probe_js, "returnByValue": True}, sid)
print("PROBE " + str(r["result"].get("value")))
shot = call("Page.captureScreenshot", {"format": "png"}, sid)
data = base64.b64decode(shot["data"])
with open(out, "wb") as f:
    f.write(data)
print(f"WROTE {out} {len(data)} bytes")
call("Target.closeTarget", {"targetId": target})
ws.close()
