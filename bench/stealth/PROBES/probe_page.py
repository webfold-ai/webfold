#!/usr/bin/env python3
"""Serves a single fingerprint-probe page for the stealth-model evidence artifact.

The page computes window.__FP__ on load (readable via CDP Runtime.evaluate)
and also POSTs the same JSON to /report so engines that can only be driven
by fetching rendered/executed output (no CDP eval) still yield a result.
Every probed property is one a real anti-bot script can read from a page —
nothing here requires a browser extension or special permission.

Usage: python3 probe_page.py <port>
Reports land in ./results/<label>.report.json when a client POSTs to /report
with header X-Probe-Label: <label>.
"""
import http.server
import json
import sys
from pathlib import Path

RESULTS_DIR = Path(__file__).parent / "results"
RESULTS_DIR.mkdir(exist_ok=True)

PROBE_JS = r"""
function collect() {
  const fp = {};
  try { fp.webdriver = navigator.webdriver; } catch (e) { fp.webdriver = "ERR:" + e; }
  try { fp.userAgent = navigator.userAgent; } catch (e) { fp.userAgent = "ERR:" + e; }
  try { fp.platform = navigator.platform; } catch (e) { fp.platform = "ERR:" + e; }
  try { fp.languages = Array.from(navigator.languages || []); } catch (e) { fp.languages = "ERR:" + e; }
  try {
    fp.plugins = Array.from(navigator.plugins || []).map(p => ({name: p.name, filename: p.filename}));
  } catch (e) { fp.plugins = "ERR:" + e; }
  try { fp.pluginsLength = navigator.plugins ? navigator.plugins.length : null; } catch (e) { fp.pluginsLength = "ERR:" + e; }
  try { fp.hasChrome = typeof window.chrome !== "undefined"; } catch (e) { fp.hasChrome = "ERR:" + e; }
  try { fp.chromeRuntimeId = (window.chrome && window.chrome.runtime && window.chrome.runtime.id) || null; } catch (e) { fp.chromeRuntimeId = "ERR:" + e; }
  try { fp.permissionsExists = typeof navigator.permissions !== "undefined"; } catch (e) { fp.permissionsExists = "ERR:" + e; }
  try { fp.screen = { width: screen.width, height: screen.height, availWidth: screen.availWidth, availHeight: screen.availHeight, colorDepth: screen.colorDepth }; } catch (e) { fp.screen = "ERR:" + e; }
  try { fp.hardwareConcurrency = navigator.hardwareConcurrency; } catch (e) { fp.hardwareConcurrency = "ERR:" + e; }
  try { fp.deviceMemory = navigator.deviceMemory; } catch (e) { fp.deviceMemory = "ERR:" + e; }
  try { fp.timezone = Intl.DateTimeFormat().resolvedOptions().timeZone; } catch (e) { fp.timezone = "ERR:" + e; }
  try { fp.timezoneOffset = new Date().getTimezoneOffset(); } catch (e) { fp.timezoneOffset = "ERR:" + e; }
  try {
    const cdcProps = Object.keys(window).filter(k => /^(cdc_|\$cdc_|\$chrome_asyncScriptInfo|__webdriver|__selenium|__driver|__fxdriver)/.test(k));
    fp.automationArtifacts = cdcProps;
  } catch (e) { fp.automationArtifacts = "ERR:" + e; }
  try { fp.documentAutomationAttr = document.documentElement.getAttribute("webdriver"); } catch (e) { fp.documentAutomationAttr = "ERR:" + e; }
  try {
    let gl = document.createElement("canvas").getContext("webgl") || document.createElement("canvas").getContext("experimental-webgl");
    if (gl) {
      const dbg = gl.getExtension("WEBGL_debug_renderer_info");
      fp.webgl = {
        vendor: gl.getParameter(gl.VENDOR),
        renderer: gl.getParameter(gl.RENDERER),
        unmaskedVendor: dbg ? gl.getParameter(dbg.UNMASKED_VENDOR_WEBGL) : null,
        unmaskedRenderer: dbg ? gl.getParameter(dbg.UNMASKED_RENDERER_WEBGL) : null,
      };
    } else { fp.webgl = "NO_WEBGL_CONTEXT"; }
  } catch (e) { fp.webgl = "ERR:" + e; }
  try {
    const c = document.createElement("canvas"); c.width = 220; c.height = 30;
    const ctx = c.getContext("2d");
    ctx.textBaseline = "top"; ctx.font = "14px 'Arial'";
    ctx.fillText("stealth-probe 0123 ☃", 2, 2);
    fp.canvasDataURLLength = c.toDataURL().length;
    fp.canvasDataURLPrefix = c.toDataURL().slice(0, 40);
  } catch (e) { fp.canvasDataURLLength = "ERR:" + e; }
  try { fp.jsHeapLimit = performance.memory ? performance.memory.jsHeapSizeLimit : null; } catch (e) { fp.jsHeapLimit = null; }
  try { fp.errorStackEngine = (new Error()).stack ? (new Error()).stack.split("\n")[0] : null; } catch (e) { fp.errorStackEngine = "ERR:" + e; }
  fp.location = String(window.location.href);
  fp.probedAt = "client";
  return fp;
}

window.__FP__ = collect();
document.title = "FP_READY";
try {
  fetch("/report", {
    method: "POST",
    headers: {"Content-Type": "application/json", "X-Probe-Label": (window.__PROBE_LABEL__ || "unknown")},
    body: JSON.stringify(window.__FP__)
  });
} catch (e) {}
document.body.innerText = JSON.stringify(window.__FP__);
"""

PAGE_TEMPLATE = """<!doctype html>
<html><head><meta charset="utf-8"><title>probe</title></head>
<body>
<script>window.__PROBE_LABEL__ = {label!r};</script>
<script>{js}</script>
</body></html>
"""


class Handler(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        pass

    def do_GET(self):
        if self.path.startswith("/healthz"):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"ok")
            return
        label = "unknown"
        if "label=" in self.path:
            label = self.path.split("label=", 1)[1].split("&", 1)[0]
        body = PAGE_TEMPLATE.format(label=label, js=PROBE_JS).encode("utf-8")
        self.send_response(200)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        if self.path == "/report":
            length = int(self.headers.get("Content-Length", 0))
            raw = self.rfile.read(length)
            label = self.headers.get("X-Probe-Label", "unknown")
            try:
                data = json.loads(raw)
            except Exception as e:
                data = {"parse_error": str(e), "raw": raw.decode("utf-8", "replace")}
            out = RESULTS_DIR / f"{label}.report.json"
            out.write_text(json.dumps(data, indent=2, default=str))
            self.send_response(204)
            self.end_headers()
            return
        self.send_response(404)
        self.end_headers()


def main():
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 8930
    server = http.server.ThreadingHTTPServer(("127.0.0.1", port), Handler)
    print(f"probe_page: listening on http://127.0.0.1:{port}/?label=<engine>", flush=True)
    server.serve_forever()


if __name__ == "__main__":
    main()
