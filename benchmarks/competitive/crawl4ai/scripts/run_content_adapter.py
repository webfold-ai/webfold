#!/usr/bin/env python3
"""Drive the existing Rust content_demo_bench adapter; reads and JSON serialization stay untimed."""
from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
from pathlib import Path


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--fixture-dir", type=Path, required=True)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--repeats", type=int, default=10)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    pages = sorted(args.fixture_dir.glob("page_*.html"))
    payload = "".join(json.dumps({"id": p.stem, "path": str(p), "url": f"http://127.0.0.1:18080/{p.name}", "repeats": args.repeats}) + "\n" for p in pages)
    run = subprocess.run([args.binary], input=payload, text=True, capture_output=True, check=False)
    rows = [json.loads(line) for line in run.stdout.splitlines() if line.strip()]
    args.out.write_text(json.dumps({"schema": 1, "track": "T1 component timing only", "arm": "webfold", "binary": args.binary, "binary_sha256": hashlib.sha256(Path(args.binary).read_bytes()).hexdigest(), "timing_boundary": "Rust to_blocks + render only; file reads, process orchestration, and JSON serialization are excluded", "results": rows, "stderr": run.stderr, "returncode": run.returncode}, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
