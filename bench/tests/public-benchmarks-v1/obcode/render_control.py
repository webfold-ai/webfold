"""Control for the `webfold scrape --render` rows: does the flag hydrate a trivial script-built page (no browser endpoint given)?
Serves a local page whose script sets innerHTML; records the markdown and elapsed_ms for plain and --render. Usage: python -I render_control.py results/<date>"""
import http.server, json, os, subprocess, sys, threading
from pathlib import Path
PAGE = b"<html><body><main id='app'>Loading application...</main><script>document.getElementById('app').innerHTML='<h1>Hydrated heading</h1><p>Rendered by script.</p>';</script></body></html>"
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.end_headers(); self.wfile.write(PAGE)
    def log_message(self, *a): pass
srv = http.server.HTTPServer(("127.0.0.1", 0), H); threading.Thread(target=srv.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{srv.server_port}/"; wf = os.environ.get("WEBFOLD_BIN", "webfold"); out = {}
for name, extra in (("plain", []), ("render", ["--render"])):
    p = subprocess.run([wf, "scrape", url, *extra, "--json"], capture_output=True, text=True, timeout=120)
    d = json.loads(p.stdout) if p.returncode == 0 else {}
    out[name] = {"exit": p.returncode, "markdown": d.get("markdown"), "elapsed_ms": d.get("elapsed_ms"), "hydrated": "Hydrated heading" in (d.get("markdown") or "")}
out["conclusion"] = ("--render without a browser endpoint did NOT execute the page script" if not out["render"]["hydrated"] else "--render executed the page script")
Path(sys.argv[1], "render_control.json").write_text(json.dumps(out, indent=1)); print(json.dumps(out, indent=1))
