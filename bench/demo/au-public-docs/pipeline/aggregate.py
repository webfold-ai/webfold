#!/usr/bin/env python3
"""Rebuild data/process-results*.json from the per-document atomic records (out/rec, out/rec-after)."""
import json, pathlib
ROOT = pathlib.Path(__file__).resolve().parent.parent
for d, name in (("rec", "process-results.json"), ("rec-after", "process-results-after.json")):
    recs = {}
    for p in (ROOT / "out" / d).glob("*.json"):
        r = json.load(open(p)); recs[r["id"]] = r
    (ROOT / "data" / name).write_text(json.dumps(recs, indent=1)); print(name, len(recs))
