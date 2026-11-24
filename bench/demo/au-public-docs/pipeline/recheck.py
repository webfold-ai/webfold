#!/usr/bin/env python3
"""Change-monitoring pass: compare data/inventory-recheck.json (a second real API pass, stage 'monitor-*') with data/inventory-raw.json.
A document counts as unchanged when its (titleId, start, rectification, type, format, extension, sizeInBytes, rectified) tuple is identical."""
import json, pathlib
ROOT = pathlib.Path(__file__).resolve().parent.parent
a = json.load(open(ROOT / "data/inventory-raw.json")); b = json.load(open(ROOT / "data/inventory-recheck.json"))
def key(d): return (d["titleId"], d["start"], d["rectificationVersionNumber"], d["type"], d["format"], d["extension"])
def val(d): return (d["sizeInBytes"], d["rectified"], d["registerId"], d["compilationNumber"])
A = {key(d): val(d) for t in a["titles"] for d in (t["documents"] or [])}
B = {key(d): val(d) for t in b["titles"] for d in (t["documents"] or [])}
out = {"expected_titles": b["expected_from_api_count"], "found_titles": b["found"], "documents_before": len(A), "documents_after": len(B),
       "new": [list(k) for k in B if k not in A], "withdrawn": [list(k) for k in A if k not in B], "changed": [list(k) for k in B if k in A and A[k] != B[k]],
       "unchanged": sum(1 for k in B if k in A and A[k] == B[k])}
log = [json.loads(l) for l in open(ROOT / "data/acquisition-log.jsonl")]
mon = [r for r in log if str(r.get("stage", "")).startswith("monitor-") and r.get("method")]
out["requests"] = len(mon); out["bytes"] = sum(r.get("bytes") or 0 for r in mon)
if mon: out["span_s"] = round((__import__("datetime").datetime.fromisoformat(mon[-1]["ts"].replace("Z", "+00:00")) - __import__("datetime").datetime.fromisoformat(mon[0]["ts"].replace("Z", "+00:00"))).total_seconds(), 1)
json.dump(out, open(ROOT / "data/monitor-pass.json", "w"), indent=1); print(json.dumps(out)[:400])
