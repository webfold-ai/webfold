#!/usr/bin/env python3
"""Make deterministic URL lists from one frozen fixture block."""
from __future__ import annotations
import argparse, json
from pathlib import Path

parser = argparse.ArgumentParser()
parser.add_argument("--fixture-dir", type=Path, required=True)
parser.add_argument("--port", type=int, required=True)
parser.add_argument("--out", type=Path, required=True)
args = parser.parse_args()
urls = [f"http://127.0.0.1:{args.port}/{p.name}" for p in sorted(args.fixture_dir.glob("page_*.html"))]
args.out.write_text(json.dumps(urls, indent=2) + "\n", encoding="utf-8")
