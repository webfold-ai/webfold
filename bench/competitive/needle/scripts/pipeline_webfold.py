#!/usr/bin/env python3
"""Pipe a NEEDLE engine's top-5 URLs through Webfold's extraction
layer and score the cleaned markdown against NEEDLE's gold labels.

One-shot, network optional. Reads JSONL from NEEDLE's `needle run`
output and writes a per-row scored JSONL for downstream `compare.py`.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
import time


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--in", dest="inp", required=True,
                    help="NEEDLE output JSONL from `needle run`")
    ap.add_argument("--out", required=True,
                    help="Output JSONL with Webfold's extracted markdown "
                         "joined to NEEDLE's gold labels")
    ap.add_argument("--webfold-bin", default="webfold",
                    help="Path to the webfold binary (default: $PATH)")
    args = ap.parse_args()

    n_in = n_out = 0
    with open(args.inp) as f, open(args.out, "w") as g:
        for line in f:
            line = line.strip()
            if not line:
                continue
            row = json.loads(line)
            n_in += 1
            results = row.get("results", [])
            top5 = results[:5]
            extracted = []
            t0 = time.perf_counter()
            for r in top5:
                url = r.get("url")
                if not url:
                    extracted.append({"url": None, "markdown": "", "error": "no url"})
                    continue
                try:
                    md = subprocess.check_output(
                        [args.webfold_bin, "scrape", url],
                        timeout=30,
                    ).decode("utf-8", errors="replace")
                    extracted.append({"url": url, "markdown": md, "error": None})
                except subprocess.CalledProcessError as e:
                    extracted.append({"url": url, "markdown": "", "error": str(e)})
                except subprocess.TimeoutExpired:
                    extracted.append({"url": url, "markdown": "", "error": "timeout"})
            us = int((time.perf_counter() - t0) * 1_000_000)
            out = {
                "query_id": row.get("query_id"),
                "vertical": row.get("vertical"),
                "gold": row.get("gold"),
                "engine": row.get("engine"),
                "engine_snippets": [r.get("snippet") for r in top5],
                "webfold_extracted": extracted,
                "latency_us": us,
            }
            g.write(json.dumps(out) + "\n")
            n_out += 1

    sys.stderr.write(f"webfold-piped {n_out}/{n_in} rows -> {args.out}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
