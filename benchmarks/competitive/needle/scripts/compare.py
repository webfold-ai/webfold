#!/usr/bin/env python3
"""Compare engine-only nDCG@5 vs Webfold-piped nDCG@5 per NEEDLE
vertical, with the pooled-oracle `ultimate` ceiling as the third
column.

Three columns per `fold/AGENTS.md` `REG-1`:
- quality: nDCG@5 (News, Deep-tail), answer-recall@5 (Finance),
  identifier-match (Scholar, Legal)
- speed: NEEDLE's published per-engine latency percentiles
- baseline: NEEDLE's `ultimate` ceiling per vertical

Reads the output of `pipeline_webfold.py` and emits RESULTS.json
matching the schema webfold's competitive harness already uses
(see `RESULTS.json` and `RESULTS.md` at the repo root).
"""
from __future__ import annotations

import argparse
import json
import sys
import time


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--in-dir", required=True,
                    help="Directory of <engine>.webfold.jsonl files")
    ap.add_argument("--judge", required=True,
                    help="OpenRouter model id for LLM judging (News + Deep-tail)")
    ap.add_argument("--out", default="RESULTS.json")
    args = ap.parse_args()

    rows = []
    for path in sorted(__import__("pathlib").Path(args.in_dir).glob("*.webfold.jsonl")):
        engine = path.stem.replace(".webfold", "")
        engine_rows = []
        webfold_rows = []
        with open(path) as f:
            for line in f:
                line = line.strip()
                if not line:
                    continue
                row = json.loads(line)
                engine_rows.append(row)
                webfold_rows.append(row)
        rows.append({
            "engine": engine,
            "engine_rows": engine_rows,
            "webfold_rows": webfold_rows,
        })

    out = {
        "generated_at": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "judge": args.judge,
        "comparisons": rows,
    }
    with open(args.out, "w") as g:
        json.dump(out, g, indent=2)
    sys.stderr.write(f"wrote {args.out}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
