#!/usr/bin/env python3
"""Derive the committed receipt files from one Lexbench run directory.

    python3 make-receipt.py <run-dir> <out-dir>

Writes per-task.tsv and summary.txt, gzips results.jsonl, and trims the
resolved_tasks digest array from run_manifest.json (the round-4 shape).
The raw rows in results.jsonl are the runner's own output; nothing here
re-scores a task.
"""
import gzip
import json
import pathlib
import shutil
import sys
from collections import Counter, defaultdict

run = pathlib.Path(sys.argv[1])
out = pathlib.Path(sys.argv[2])
out.mkdir(parents=True, exist_ok=True)

rows = [json.loads(line) for line in open(run / "results.jsonl", encoding="utf-8")]

with open(out / "per-task.tsv", "w", encoding="utf-8") as f:
    f.write("task\tsubset\tlayer\tdriver\tstatus\tfailure_class\tfailure_origin\tduration_ms\n")
    for r in rows:
        failure = r.get("failure") or {}
        f.write("\t".join([
            r["task_id"], r["subset_id"], r["layer"], r["driver"], r["status"],
            failure.get("class") or "", str(failure.get("kernel_workitem", "")).lower(),
            str(r.get("duration_ms", "")),
        ]) + "\n")

by_subset = defaultdict(Counter)
for r in rows:
    by_subset[r["subset_id"]][r["status"]] += 1
totals = Counter(r["status"] for r in rows)
with open(out / "summary.txt", "w", encoding="utf-8") as f:
    f.write(f"{totals.get('pass', 0)} passed, {totals.get('fail', 0)} failed, "
            f"{totals.get('unsupported', 0)} unsupported of {len(rows)} rows\n")
    for subset in sorted(by_subset):
        counts = by_subset[subset]
        detail = ", ".join(f"{k}={v}" for k, v in sorted(counts.items()))
        f.write(f"{subset}: {counts.get('pass', 0)}/{sum(counts.values())} ({detail})\n")

with open(run / "results.jsonl", "rb") as src, gzip.open(out / "results.jsonl.gz", "wb", compresslevel=9) as dst:
    shutil.copyfileobj(src, dst)

manifest = json.load(open(run / "run_manifest.json", encoding="utf-8"))
manifest.pop("resolved_tasks", None)
json.dump(manifest, open(out / "run_manifest.json", "w", encoding="utf-8"), indent=1)

for name in ("scorecard.md", "scores.json", "host_summary.json"):
    shutil.copyfile(run / name, out / name)
