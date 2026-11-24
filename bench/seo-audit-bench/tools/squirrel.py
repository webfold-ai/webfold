"""squirrelscan adapter: `squirrel audit <url> --format json -o <file>` (npm squirrelscan 0.0.190)."""
from __future__ import annotations

import json
from pathlib import Path

from tools.common import TOOLS_DIR, child_env, result_template, run_measured, tail

NAME = "squirrel"
BIN = TOOLS_DIR / "node_modules" / ".bin" / "squirrel"
SEVERITY = {"error": "error", "warning": "warning", "warn": "warning", "info": "info"}
# Checks in issues[] whose status is not a failure are not findings.
NON_FINDING_STATUS = {"pass", "passed", "not-measured", "skipped", "not_applicable"}


def _urls_of(check: dict) -> list[str]:
    """Page URLs of a check. Issues use affectedPages; infoChecks use pages (capped at 10 by the tool,
    see pagesHasMore in the report)."""
    urls: list[str] = []
    for item in (check.get("affectedPages") or check.get("pages") or []):
        if isinstance(item, str):
            urls.append(item)
        elif isinstance(item, dict):
            u = item.get("url") or item.get("pageUrl")
            if isinstance(u, str):
                urls.append(u)
    return urls


def parse(doc: dict) -> tuple[list[dict], int | None]:
    findings: list[dict] = []
    for issue in doc.get("issues", []):
        severity = SEVERITY.get(issue.get("severity"), "warning")
        rule = issue.get("ruleId")
        checks = issue.get("checks") or [{}]
        for check in checks:
            if check.get("status") in NON_FINDING_STATUS:
                continue
            urls = _urls_of(check) or [None]
            for url in urls:
                findings.append({
                    "rule": rule,
                    "url": url,
                    "severity": severity,
                    "message": check.get("message") or issue.get("name", ""),
                    "check": check.get("name"),
                })
    # info checks are advisory notes that squirrelscan reports separately
    for info in doc.get("infoChecks", []):
        urls = _urls_of(info) or [None]
        for url in urls:
            findings.append({
                "rule": info.get("ruleId"),
                "url": url,
                "severity": "info",
                "message": info.get("message", ""),
                "check": info.get("name"),
            })
    pages = None
    meta = doc.get("meta") or {}
    if isinstance(meta.get("totalPages"), int):
        pages = meta["totalPages"]
    return findings, pages


def run(url: str, max_pages: int, out_dir: Path, timeout: int = 600) -> dict:
    out_dir = Path(out_dir).resolve()
    res = result_template()
    raw_path = out_dir / "squirrel-report.json"
    res["raw_path"] = str(raw_path)
    if not BIN.exists():
        res["error"] = f"squirrelscan binary not found at {BIN}; run: npm install --prefix .tools squirrelscan@0.0.190"
        return res
    stdout = out_dir / "squirrel-stdout.txt"
    stderr = out_dir / "squirrel-stderr.txt"
    # Fresh content store per run, so a cached previous run cannot change the crawl. --refresh ignores
    # the page cache. --offline skips cloud features and publishing.
    cmd = [str(BIN), "audit", url, "--format", "json", "-o", str(raw_path), "--max-pages", str(max_pages),
           "--offline", "--refresh", "--content-store", str(out_dir / "squirrel-content-store.db"),
           "--fullReport", "--no-publish", "-y", "--no-ephemeral"]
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
        res["error"] = f"exit {measured['exit_code']}: {tail(stderr, 800) or tail(stdout, 800)}"
        return res
    try:
        doc = json.loads(raw_path.read_bytes().decode("utf-8"))
    except (OSError, json.JSONDecodeError, UnicodeDecodeError) as exc:
        res["error"] = f"report not parseable: {exc}"
        return res
    findings, pages = parse(doc)
    res["findings"] = findings
    res["pages_audited"] = pages
    res["ok"] = True
    return res
