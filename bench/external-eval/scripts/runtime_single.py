#!/usr/bin/env python3
"""Single-thread runtime on the ScrapingHub set (181 pages), from data/out/sh-single.
Writes results/runtime_single_thread.json: pages/s from the sum of per-page extraction times
(single worker, no contention from this harness)."""
import gzip
import json
import statistics
from pathlib import Path

EXT = Path(__file__).resolve().parent.parent
OUT = EXT / "data" / "out" / "sh-single"
rows = {}
for f in sorted(OUT.glob("*.json.gz")):
    d = json.load(gzip.open(f, "rt", encoding="utf-8"))
    ms = [v["ms"] for v in d["results"].values()]
    total_s = sum(ms) / 1000.0
    rows[f.stem.replace(".json", "")] = {
        "pages": len(ms),
        "median_ms_per_page": round(statistics.median(ms), 2),
        "pages_per_second": round(len(ms) / total_s, 2),
        "errors": d["meta"]["errors"],
    }
(EXT / "results" / "runtime_single_thread.json").write_text(json.dumps({
    "machine": "4 vCPU Intel Xeon @ 2.80GHz, 15 GB RAM, shared with other agents; 1 worker",
    "python": "3.13.16", "set": "ScrapingHub article-extraction-benchmark, 181 pages",
    "tools": rows}, indent=2), encoding="utf-8")
print(json.dumps(rows, indent=1))
