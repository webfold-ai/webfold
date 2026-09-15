#!/usr/bin/env python3
"""Matched local-HTTP Crawl4AI job using the upstream arun_many configuration."""
from __future__ import annotations

import argparse
import asyncio
import hashlib
import json
import platform
import sys
import time
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path

from crawl4ai import AsyncWebCrawler, BrowserConfig, CacheMode, CrawlerRunConfig, MemoryAdaptiveDispatcher
import crawl4ai


def markdown_of(result) -> str:
    value = getattr(result, "markdown", "")
    return getattr(value, "raw_markdown", str(value))


async def run(args) -> dict:
    urls = json.loads(Path(args.urls_json).read_text(encoding="utf-8"))
    config = CrawlerRunConfig(wait_for_images=False, verbose=False, cache_mode=CacheMode.BYPASS)
    dispatcher = MemoryAdaptiveDispatcher(max_session_permit=args.concurrency, monitor=None)
    started = time.perf_counter_ns()
    async with AsyncWebCrawler(config=BrowserConfig(verbose=False)) as crawler:
        results = await crawler.arun_many(urls=urls, config=config, dispatcher=dispatcher)
    elapsed = time.perf_counter_ns() - started
    rows = []
    for requested_url, result in zip(urls, results):
        text = markdown_of(result)
        response_url = str(getattr(result, "url", "") or "")
        rows.append({"requested_url": requested_url, "response_url": response_url, "success": bool(getattr(result, "success", False)), "markdown": text, "markdown_sha256": hashlib.sha256(text.encode()).hexdigest(), "error": str(getattr(result, "error_message", "") or "")})
    try: installed_version=version("crawl4ai")
    except PackageNotFoundError: installed_version="unknown"
    return {"schema": 1, "arm": "crawl4ai", "source": "unclecode/crawl4ai@862f6bccb9c063f49b9d42701baa0eea17a4993f", "crawl4ai_version": installed_version, "python": sys.version, "platform": platform.platform(), "contract": {"transport": "local HTTP", "cache_mode": "BYPASS", "wait_for_images": False, "max_sessions": args.concurrency, "browser": "Crawl4AI default Playwright chromium"}, "elapsed_ns": elapsed, "urls": rows}


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--urls-json", required=True)
    parser.add_argument("--concurrency", type=int, required=True)
    parser.add_argument("--out", required=True)
    args = parser.parse_args()
    result = asyncio.run(run(args))
    Path(args.out).parent.mkdir(parents=True, exist_ok=True)
    Path(args.out).write_text(json.dumps(result, indent=2) + "\n", encoding="utf-8")


if __name__ == "__main__":
    main()
