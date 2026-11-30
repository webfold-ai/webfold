#!/usr/bin/env python3
# Raw CDP probe — bypass Playwright, watch webfold's exact wire behaviour on
# the create-target → attach → navigate path, with timestamps. Shows whether
# Page.navigate returns and whether webfold keeps responding after it.
import json, os, time, threading, websocket

WS = os.environ.get("WS", "ws://127.0.0.1:9223")
PAGE_URL = os.environ.get("URL", "http://127.0.0.1:8099/test.html")
COUNTS = {"results": 0, "errors": 0, "events": 0}
t0 = time.time()
def ts(): return f"{time.time()-t0:6.2f}s"

ws = websocket.create_connection(WS, timeout=8)
_id = 0
def send(method, params=None, sessionId=None):
    global _id; _id += 1
    m = {"id": _id, "method": method, "params": params or {}}
    if sessionId: m["sessionId"] = sessionId
    ws.send(json.dumps(m)); print(f"{ts()} → #{_id} {method}")
    return _id

stop = False
def reader():
    while not stop:
        try:
            raw = ws.recv()
        except Exception as e:
            print(f"{ts()} ✗ recv: {e}"); return
        if not raw: return
        m = json.loads(raw)
        if "id" in m and ("result" in m or "error" in m):
            tag = "result" if "result" in m else "ERROR"
            COUNTS["results" if tag == "result" else "errors"] += 1
            print(f"{ts()} ← #{m['id']} {tag}: {json.dumps(m.get('result', m.get('error')))[:120]}")
        elif "method" in m:
            COUNTS["events"] += 1
            print(f"{ts()} ⇐ event {m['method']}  {json.dumps(m.get('params', {}))[:90]}")
th = threading.Thread(target=reader, daemon=True); th.start()

send("Target.setAutoAttach", {"autoAttach": True, "waitForDebuggerOnStart": False, "flatten": True})
time.sleep(0.2)
send("Target.createTarget", {"url": "about:blank"})
time.sleep(0.4)
send("Page.enable", sessionId="WFS-1")
send("Runtime.enable", sessionId="WFS-1")
send("Page.navigate", {"url": PAGE_URL}, sessionId="WFS-1")
time.sleep(1.0)
# does webfold STILL respond after navigate? probe with a cheap call
send("Runtime.evaluate", {"expression": "document.title", "returnByValue": True}, sessionId="WFS-1")
time.sleep(1.0)
# inspection / emulation / target methods that need no node id
send("Emulation.setDeviceMetricsOverride", {"width": 800, "height": 600, "deviceScaleFactor": 1, "mobile": False}, sessionId="WFS-1")
send("Page.getLayoutMetrics", sessionId="WFS-1")
send("Accessibility.getFullAXTree", sessionId="WFS-1")
send("DOMSnapshot.captureSnapshot", {"computedStyles": ["color", "display"]}, sessionId="WFS-1")
send("webfold.auditAccessibility", sessionId="WFS-1")
send("Page.captureScreenshot", {"format": "png"}, sessionId="WFS-1")
send("Page.printToPDF", {"printBackground": True}, sessionId="WFS-1")
send("Target.getTargets")
time.sleep(1.5)
stop = True
print(f"{ts()} done")
print("PROBE_SUMMARY " + json.dumps(COUNTS))
