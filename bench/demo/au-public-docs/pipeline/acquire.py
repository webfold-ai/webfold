#!/usr/bin/env python3
"""Polite, logged HTTP acquisition for the au-public-docs demo.

Every request (including robots.txt probes, 403/404 responses and retries) appends one JSON line to
data/acquisition-log.jsonl. View A of the demo replays that file and nothing else.

Rules enforced here: honest User-Agent, no credentials, >= per-host minimum spacing
(legislation.gov.au honours its robots.txt Crawl-delay of 10 s; other hosts >= 1.2 s), bounded retries.
"""
import hashlib, json, os, ssl, sys, time, urllib.request, urllib.error, urllib.parse, datetime, pathlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
LOG = ROOT / "data" / "acquisition-log.jsonl"
UA = "webfold-demo-research/0.1 (public-documents provenance demo; contact via repository webfold-ai/webfold-bench)"
MIN_DELAY = {"www.legislation.gov.au": 10.0, "api.prod.legislation.gov.au": 1.5}
DEFAULT_DELAY = 1.5
_last = {}
CTX = ssl.create_default_context(cafile=os.environ.get("SSL_CERT_FILE") or "/root/.ccr/ca-bundle.crt")
MAX_BYTES = 40 * 1024 * 1024


def now():
    return datetime.datetime.now(datetime.timezone.utc).isoformat(timespec="milliseconds").replace("+00:00", "Z")


def fetch(url, dest=None, stage="", note="", retries=2, accept=None):
    host = urllib.parse.urlsplit(url).netloc
    delay = MIN_DELAY.get(host, DEFAULT_DELAY)
    attempt = 0
    while True:
        wait = _last.get(host, 0) + delay - time.time()
        if wait > 0:
            time.sleep(wait)
        t0 = time.time()
        rec = {"ts": now(), "stage": stage, "note": note, "method": "GET", "url": url, "host": host,
               "retry": attempt, "min_delay_s": delay}
        body = b""
        retryable = False
        try:
            req = urllib.request.Request(url, headers={"User-Agent": UA, **({"Accept": accept} if accept else {})})
            with urllib.request.urlopen(req, timeout=60, context=CTX) as r:
                body = r.read(MAX_BYTES + 1)
                rec.update(status=r.status, content_type=r.headers.get("Content-Type"), final_url=r.geturl(),
                           last_modified=r.headers.get("Last-Modified"), server_date=r.headers.get("Date"))
        except urllib.error.HTTPError as e:
            body = e.read(200000)
            rec.update(status=e.code, content_type=e.headers.get("Content-Type"), error=f"HTTP {e.code}")
            retryable = e.code >= 500 or e.code == 429
        except Exception as e:  # network error / timeout
            rec.update(status=None, error=f"{type(e).__name__}: {e}")
            retryable = True
        _last[host] = time.time()
        rec["duration_ms"] = int((time.time() - t0) * 1000)
        rec["bytes"] = len(body)
        rec["sha256"] = hashlib.sha256(body).hexdigest() if body else None
        if len(body) > MAX_BYTES:
            rec["error"] = "exceeds MAX_BYTES; not saved"
            body = b""
        ok = rec.get("status") == 200
        if ok and dest:
            p = pathlib.Path(dest); p.parent.mkdir(parents=True, exist_ok=True); p.write_bytes(body)
            rec["saved_as"] = str(p.resolve().relative_to(ROOT)) if ROOT in p.resolve().parents else str(p)
        LOG.parent.mkdir(parents=True, exist_ok=True)
        with open(LOG, "a") as f:
            f.write(json.dumps(rec) + "\n")
        if retryable and attempt < retries:
            attempt += 1
            time.sleep(2 ** attempt)
            continue
        return rec, body


if __name__ == "__main__":
    url = sys.argv[1]; dest = sys.argv[2] if len(sys.argv) > 2 else None
    rec, body = fetch(url, dest, stage=os.environ.get("STAGE", "adhoc"))
    print(json.dumps({k: rec.get(k) for k in ("status", "bytes", "sha256", "duration_ms")}))
