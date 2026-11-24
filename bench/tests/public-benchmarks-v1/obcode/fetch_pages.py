"""Polite one-shot fetch of the gold source pages (protocol section 2). Writes data/pages/<n>.html + results/<date>/pages.json (no page text)."""
import hashlib
import json
import sys
import threading
import time
import urllib.parse
import urllib.request
import urllib.robotparser
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
UA = "webfold-bench-eval/1.0 (research; no contact)"
MAX_BYTES = 8 * 1024 * 1024
MIN_GAP_S = 2.0
_last = {}
_lock = threading.Lock()
_robots = {}


def robots_ok(url):
    p = urllib.parse.urlsplit(url)
    host = p.scheme + "://" + p.netloc
    with _lock:
        rp = _robots.get(host)
    if rp is None:
        rp = urllib.robotparser.RobotFileParser()
        try:
            req = urllib.request.Request(host + "/robots.txt", headers={"User-Agent": UA})
            body = urllib.request.urlopen(req, timeout=20).read(1 << 20).decode("utf-8", "replace")
            rp.parse(body.splitlines())
        except Exception:
            rp.parse([])  # unreadable robots.txt: no restrictions published
        with _lock:
            _robots[host] = rp
    return rp.can_fetch(UA, url)


def polite_wait(host):
    while True:
        with _lock:
            now = time.time()
            if now - _last.get(host, 0) >= MIN_GAP_S:
                _last[host] = now
                return
        time.sleep(0.2)


def fetch(item):
    idx, url, outdir = item
    rec = {"idx": idx, "url": url, "fetched_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())}
    host = urllib.parse.urlsplit(url).netloc
    if not robots_ok(url):
        rec["status"] = "robots_disallow"
        return rec
    polite_wait(host)
    try:
        req = urllib.request.Request(url, headers={"User-Agent": UA, "Accept": "text/html,application/xhtml+xml;q=0.9,*/*;q=0.5"})
        t0 = time.time()
        with urllib.request.urlopen(req, timeout=30) as r:
            body = r.read(MAX_BYTES + 1)
            rec.update(http=r.status, final_url=r.geturl(), content_type=r.headers.get("Content-Type", ""), ms=int((time.time() - t0) * 1000))
        rec["truncated"] = len(body) > MAX_BYTES
        body = body[:MAX_BYTES]
        rec.update(bytes=len(body), sha256=hashlib.sha256(body).hexdigest())
        rec["status"] = "ok" if body else "empty"
        (outdir / f"{idx}.html").write_bytes(body)
    except urllib.error.HTTPError as e:
        rec.update(status="http_error", http=e.code)
    except Exception as e:  # noqa: BLE001
        rec.update(status="error", error=f"{type(e).__name__}: {e}"[:200])
    return rec


def run(urls_by_idx, outdir, manifest_path):
    outdir.mkdir(parents=True, exist_ok=True)
    with ThreadPoolExecutor(2) as ex:
        recs = list(ex.map(fetch, [(i, u, outdir) for i, u in urls_by_idx]))
    manifest_path.parent.mkdir(parents=True, exist_ok=True)
    manifest_path.write_text(json.dumps(recs, indent=1))
    return recs
