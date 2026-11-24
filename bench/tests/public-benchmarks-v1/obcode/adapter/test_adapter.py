"""Offline contract test for webfold_backend (no network, no keys): serves a local HTML page and checks the runner-facing shape."""
import http.server, os, sys, threading, unittest
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
import webfold_backend as W

PAGE = b"<html><head><title>t</title></head><body><nav>menu</nav><main><h1>Doc</h1><p>Use POST /v1/widgets with the field widget_name.</p></main><footer>foot</footer></body></html>"


class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200); self.send_header("Content-Type", "text/html"); self.end_headers(); self.wfile.write(PAGE)
    def log_message(self, *a): pass


class Fake:
    def search(self, q, *, max_results=8): return [{"url": "u", "title": "t", "snippet": q}]


class T(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.srv = http.server.HTTPServer(("127.0.0.1", 0), H); threading.Thread(target=cls.srv.serve_forever, daemon=True).start()
        cls.url = f"http://127.0.0.1:{cls.srv.server_port}/doc"
    @classmethod
    def tearDownClass(cls): cls.srv.shutdown()
    def test_fetch_shape(self):
        b = W.WebfoldFetch(Fake()); p = b.fetch(self.url)
        for k in ("url", "title", "content", "_truncated", "_status_code"): self.assertIn(k, p)
        self.assertIn("widget_name", p["content"]); self.assertFalse(p["_truncated"]); self.assertLessEqual(len(p["content"]), W.CAP)
        st = W.runner_search.page_text_stats({"url": p["url"], "title": p["title"], "content": p["content"]})
        self.assertGreater(st["tokens_est"], 0)
        flags = W.runner_search._pop_flags(dict(p)); self.assertIn("truncated", flags)
    def test_search_delegates(self): self.assertEqual(W.WebfoldFetch(Fake()).search("q")[0]["snippet"], "q")
    def test_search_requires_vendor(self):
        with self.assertRaises(RuntimeError): W.WebfoldFetch().search("q")
    def test_bad_url_raises(self):
        with self.assertRaises(RuntimeError): W.WebfoldFetch().fetch("http://127.0.0.1:1/nothing")


if __name__ == "__main__": unittest.main()
