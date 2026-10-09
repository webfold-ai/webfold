#!/usr/bin/env python3
"""Run only the released Webfold CLI over a local HTTP corpus.

The launcher provides bounded request concurrency; every extraction is the
released Webfold binary's `scrape` path, including its process startup.  This
is a transport adapter, not a substitute parser or extractor.
"""
from __future__ import annotations

import argparse
import asyncio
import hashlib
import json
import platform
import subprocess
import time
from pathlib import Path


async def one(binary: str, url: str, sem: asyncio.Semaphore) -> dict:
    async with sem:
        started = time.perf_counter_ns()
        proc = await asyncio.create_subprocess_exec(binary, "scrape", url, stdout=asyncio.subprocess.PIPE, stderr=asyncio.subprocess.PIPE)
        stdout, stderr = await proc.communicate()
        text = stdout.decode("utf-8", "replace")
        return {"url": url, "success": proc.returncode == 0, "markdown": text, "markdown_sha256": hashlib.sha256(text.encode()).hexdigest(), "error": stderr.decode("utf-8", "replace"), "elapsed_ns": time.perf_counter_ns() - started}


async def run(args) -> dict:
    urls = json.loads(Path(args.urls_json).read_text(encoding="utf-8"))
    sem = asyncio.Semaphore(args.concurrency)
    started = time.perf_counter_ns()
    rows = await asyncio.gather(*(one(args.binary, url, sem) for url in urls))
    elapsed = time.perf_counter_ns() - started
    return {"schema": 1, "arm": "webfold", "source": "webfold release binary supplied by coordinator; checkout may be dirty", "binary": args.binary, "binary_sha256": hashlib.sha256(Path(args.binary).read_bytes()).hexdigest(), "platform": platform.platform(), "contract": {"transport": "local HTTP", "cache": "no benchmark cache", "concurrency": args.concurrency, "adapter": "bounded launcher of released `webfold scrape`; product CLI has no released batch subcommand"}, "elapsed_ns": elapsed, "urls": rows}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--urls-json", required=True)
    parser.add_argument("--concurrency", type=int, required=True)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--out", required=True)
    args = parser.parse_args()
    Path(args.out).write_text(json.dumps(asyncio.run(run(args)), indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
