"""SEOmator adapter: `seomator audit <url> --crawl --format json` (npm @seomator/seo-audit 8.0.1)."""
from __future__ import annotations

import json
from pathlib import Path

from tools.common import TOOLS_DIR, child_env, result_template, run_measured, tail

NAME = "seomator"
BIN = TOOLS_DIR / "node_modules" / ".bin" / "seomator"
# Results with these statuses are findings. pass and not-measured are not findings.
STATUS_SEVERITY = {"fail": "error", "warn": "warning"}


def _page_urls(details: dict) -> list[str]:
    """Pull page URLs out of a SEOmator result's details, whichever shape the rule uses."""
    urls: list[str] = []
    for key in ("pageUrl", "url", "page"):
        value = details.get(key)
        if isinstance(value, str):
            urls.append(value)
    for key in ("pages", "affectedPages", "urls", "pageUrls"):
        value = details.get(key)
        if isinstance(value, list):
            for item in value:
                if isinstance(item, str):
                    urls.append(item)
                elif isinstance(item, dict):
                    u = item.get("url") or item.get("pageUrl")
                    if isinstance(u, str):
                        urls.append(u)
    seen: list[str] = []
    for u in urls:
        if u not in seen:
            seen.append(u)
    return seen


def parse(doc: dict) -> tuple[list[dict], int | None]:
    findings: list[dict] = []
    for category in doc.get("categoryResults", []):
        for result in category.get("results", []):
            severity = STATUS_SEVERITY.get(result.get("status"))
            if severity is None:
                continue
            details = result.get("details") or {}
            urls = _page_urls(details) or [None]
            for url in urls:
                findings.append({
                    "rule": result.get("ruleId"),
                    "url": url,
                    "severity": severity,
                    "message": result.get("message", ""),
                    "category": category.get("categoryId"),
                })
    pages = None
    crawled = doc.get("crawledPages")
    if isinstance(crawled, int):
        pages = crawled
    return findings, pages


def run(url: str, max_pages: int, out_dir: Path, timeout: int = 600) -> dict:
    out_dir = Path(out_dir).resolve()
    res = result_template()
    raw_path = out_dir / "seomator-raw.json"
    res["raw_path"] = str(raw_path)
    if not BIN.exists():
        res["error"] = f"SEOmator binary not found at {BIN}; run: npm install --prefix .tools @seomator/seo-audit@8.0.1"
        return res
    stdout = out_dir / "seomator-stdout.json"
    stderr = out_dir / "seomator-stderr.txt"
    cmd = [str(BIN), "audit", url, "--crawl", "--max-pages", str(max_pages), "--format", "json",
           "--no-save", "--fail-under", "0", "--timeout", "30000"]
    measured = run_measured(cmd, out_dir, stdout, stderr, env=child_env(), timeout=timeout)
    res.update({k: measured[k] for k in ("exit_code", "wall_s", "cpu_s", "peak_rss_mb", "tree_peak_rss_mb", "tree_max_procs",
                                       "timed_out")})
    if measured.get("spawn_error"):
        res["error"] = measured["spawn_error"]
        return res
    if measured["timed_out"]:
        res["error"] = f"timed out after {timeout} s"
        return res
    if measured["exit_code"] != 0:
        res["error"] = f"exit {measured['exit_code']}: {tail(stderr, 800)}"
        return res
    try:
        doc = json.loads(stdout.read_bytes().decode("utf-8"))
    except (json.JSONDecodeError, UnicodeDecodeError) as exc:
        res["error"] = f"unparseable JSON on stdout: {exc}"
        return res
    raw_path.write_bytes(stdout.read_bytes())
    findings, pages = parse(doc)
    res["findings"] = findings
    res["pages_audited"] = pages
    res["ok"] = True
    return res
