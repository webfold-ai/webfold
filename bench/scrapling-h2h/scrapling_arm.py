#!/usr/bin/env python3
"""The Scrapling arm of bench/scrapling-h2h: the only part that has to be Python, because Scrapling is a Python library.

  python scrapling_arm.py <base-url> <static.html> <repeats> [chromium-path]

Prints one JSON object {"parse": …, "fetch": …, "dynamic": …} of median/p95 milliseconds and failure counts. The fixture
server, the expected values and the webfold arms live in the Rust harness (src/main.rs), which starts this script.
"""
import json, statistics, sys, time

from scrapling.fetchers import FetcherSession, StealthyFetcher
from scrapling.parser import Selector

base, html_path, n, chrome = sys.argv[1], sys.argv[2], int(sys.argv[3]), (sys.argv[4] if len(sys.argv) > 4 else "")
html = open(html_path, encoding="utf-8").read()
ROWS = 2000
EXPECT = [f"item-{i:04d}" for i in range(ROWS)]


def extract(page):
    return page.css("title::text").get(), [str(r) for r in page.css("tr td:first-child::text")], len(page.css("a"))


def check(t):
    return t[0] == "Quarterly figures" and t[1] == EXPECT and t[2] == 21


def timed(fn):
    ts, fails = [], []
    for _ in range(n):
        t = time.perf_counter()
        try:
            ok = fn()
        except Exception as e:  # noqa: BLE001
            ok = f"{type(e).__name__}: {e}"
        ts.append(time.perf_counter() - t)
        if ok is not True:
            fails.append(str(ok)[:160])
    ts.sort()
    return {"n": len(ts), "median_ms": round(1000 * statistics.median(ts), 1), "p95_ms": round(1000 * ts[int(0.95 * (len(ts) - 1))], 1), "failed": len(fails), "first_failure": fails[0] if fails else None}


out = {"parse": timed(lambda: check(extract(Selector(html))))}
with FetcherSession(impersonate="chrome") as s:
    out["fetch"] = timed(lambda: check(extract(s.get(base + "/static"))))
if chrome:
    def dynamic():
        r = StealthyFetcher.fetch(base + "/app", headless=True, executable_path=chrome, extra_flags=["--no-sandbox"], wait_selector="#out:not(:empty)", network_idle=False)
        return len(r.css("li.row")) == 200 and r.css("#out::text").get() == "answer=42" and r.css("title::text").get() == "app-ready"
    out["dynamic"] = timed(dynamic)
print(json.dumps(out))
