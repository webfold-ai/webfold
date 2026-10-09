#!/usr/bin/env python3
"""Run the pinned 47-target rendered acquisition sweep with two browsers max."""

from __future__ import annotations

import asyncio
import base64
import hashlib
import json
import os
import signal
import time
from pathlib import Path
from typing import Any


ROOT = Path(__file__).resolve().parents[5]
OUT = Path(__file__).resolve().parent
BINARY = Path("/tmp/webfold-recovery-render-v2")
CONTRACTS = ROOT / "benchmarks/review/repairs/recovery-wave1/contracts.json"
PIN_FILE = ROOT / "benchmarks/review/repairs/recovery-wave1/render-v2/build.json"
FIRST_TWO = OUT / "results-first2.json"
ARIA_295 = OUT / "cases/295/attempts/aria-hidden-opt-in/receipt.json"
ACTION_BUDGET = 3
TIMEOUT_SECONDS = 30
PROCESS_LIMIT_SECONDS = 45
MAX_BROWSERS = 2

WAIT_TEXTS = {
    "39": ["Timepicker", "timeChange", "min_time"],
    "155": ["8 July 2021", "No Change-log"],
    "295": ["ecloud_floatingip", "floating_ip_id", "Example Usage"],
    "457": ["Energizing Smoothie", "Preparation", "watermelon"],
    "622": ["Locust III", "Description", "Benefits"],
    "977": ["readTransport", "RetrievedTransport", "/transports/"],
    "107": ["クラウドファウンディング", "投資家"],
    "232": ["SSL-Zertifikate", "HTTP/3"],
    "341": ["AI Decision Engine", "API-first integration"],
    "644": ["Usage Monitoring", "page-based plans"],
    "698": ["World-Class Web3 Education", "NFTs & Digital Ownership"],
    "738": ["BrainLink Pro", "新闻资讯"],
    "742": ["HUD Income Limits", "FY 2026"],
    "897": ["Prevarian", "HEALTHCARE REAL ESTATE", "New Development"],
    "916": ["Seamless Battery Circularity", "Pioneering the future"],
}


def digest(raw: bytes) -> str:
    return hashlib.sha256(raw).hexdigest()


def descriptor(path: Path) -> dict[str, Any]:
    raw = path.read_bytes()
    return {"path": path.relative_to(ROOT).as_posix(), "bytes": len(raw), "sha256": digest(raw)}


def documents_bundle(snapshot: dict[str, Any]) -> str:
    documents: list[tuple[str, str]] = []
    if isinstance(snapshot.get("html"), str):
        documents.append((str(snapshot.get("final_url") or ""), snapshot["html"]))
    for frame in snapshot.get("frames", []) or []:
        if isinstance(frame, dict) and isinstance(frame.get("html"), str) and isinstance(frame.get("url"), str):
            documents.append((frame["url"], frame["html"]))
    return "".join(
        f"=== document {index} url={url} ===\n{body}\n"
        for index, (url, body) in enumerate(documents)
    )


def parse_output(raw: bytes) -> tuple[dict[str, Any] | None, str | None]:
    try:
        value = json.loads(raw.decode("utf-8"))
        if isinstance(value, str):
            value = json.loads(value)
        if not isinstance(value, dict):
            return None, "CLI JSON top-level value is not an object"
        return value, None
    except Exception as exc:  # preserve raw bytes and make parse failure explicit
        return None, f"{type(exc).__name__}: {exc}"


async def run_case(case: dict[str, Any], pin: dict[str, Any], semaphore: asyncio.Semaphore) -> dict[str, Any]:
    cid = str(case["id"])
    target_dir = OUT / "cases" / cid
    target_dir.mkdir(parents=True, exist_ok=True)
    command = [
        str(BINARY), "scrape", case["requested_url"],
        "--action-budget", str(ACTION_BUDGET),
        "--timeout", str(TIMEOUT_SECONDS),
        "--render", "--recovery-json", "--screenshot",
    ]
    for term in WAIT_TEXTS.get(cid, []):
        command += ["--wait-for", term]

    async with semaphore:
        started = time.monotonic()
        proc = await asyncio.create_subprocess_exec(
            *command,
            stdout=asyncio.subprocess.PIPE,
            stderr=asyncio.subprocess.PIPE,
            start_new_session=True,
        )
        try:
            raw_stdout, raw_stderr = await asyncio.wait_for(
                proc.communicate(), timeout=PROCESS_LIMIT_SECONDS
            )
            timed_out = False
            exit_code = proc.returncode
        except asyncio.TimeoutError:
            os.killpg(proc.pid, signal.SIGKILL)
            raw_stdout, raw_stderr = await proc.communicate()
            timed_out = True
            exit_code = 124
        elapsed = round(time.monotonic() - started, 3)

    (target_dir / "cli.json").write_bytes(raw_stdout)
    (target_dir / "stderr.txt").write_bytes(raw_stderr)
    payload, parse_error = parse_output(raw_stdout)
    snapshot = payload.get("snapshot", {}) if payload else {}
    markdown = payload.get("markdown", "") if payload else ""
    if not isinstance(markdown, str):
        markdown = ""
        parse_error = parse_error or "CLI JSON markdown field is not a string"
    bundle = documents_bundle(snapshot) if isinstance(snapshot, dict) else ""
    (target_dir / "markdown.md").write_text(markdown, encoding="utf-8")
    (target_dir / "rendered-source.txt").write_text(bundle, encoding="utf-8")
    (target_dir / "observed-dom.txt").write_text(bundle, encoding="utf-8")

    screenshot_desc = None
    encoded = snapshot.get("screenshot_png_base64") if isinstance(snapshot, dict) else None
    if encoded:
        try:
            screenshot = base64.b64decode(encoded, validate=True)
            (target_dir / "screenshot.png").write_bytes(screenshot)
            screenshot_desc = descriptor(target_dir / "screenshot.png")
        except Exception as exc:
            parse_error = parse_error or f"screenshot decode failed: {type(exc).__name__}: {exc}"

    row: dict[str, Any] = {
        "id": cid,
        "requested_url": case["requested_url"],
        "final_url": snapshot.get("final_url") if isinstance(snapshot, dict) else None,
        "command": command,
        "exit_code": exit_code,
        "process_timeout": timed_out,
        "wall_seconds": elapsed,
        "binary_sha256": pin["binary"]["sha256"],
        "source_set_sha256": pin["source"]["source_set_sha256"],
        "source_archive_sha256": pin["source_archive_sha256"],
        "stdout_origin": "full_cli_json.markdown",
        "full_cli_json": descriptor(target_dir / "cli.json"),
        "stdout": descriptor(target_dir / "markdown.md"),
        "stderr": descriptor(target_dir / "stderr.txt"),
        "rendered_source": descriptor(target_dir / "rendered-source.txt") if bundle else None,
        "observed_dom": descriptor(target_dir / "observed-dom.txt") if bundle else None,
        "screenshot": screenshot_desc,
        "snapshot_state": snapshot.get("state") if isinstance(snapshot, dict) else None,
        "snapshot_title": snapshot.get("title") if isinstance(snapshot, dict) else None,
        "http_status": snapshot.get("http_status") if isinstance(snapshot, dict) else None,
        "blockers": snapshot.get("blockers", []) if isinstance(snapshot, dict) else [],
        "markdown_bytes": len(markdown.encode("utf-8")),
        "frame_count": len(snapshot.get("frames", [])) if isinstance(snapshot, dict) else 0,
        "parse_error": parse_error,
        "attempt_policy": "default rendered acquisition",
    }
    receipt_path = target_dir / "receipt.json"
    receipt_path.write_text(json.dumps(row, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    return row


def load_first_two(contracts: dict[str, Any], pin: dict[str, Any]) -> dict[str, dict[str, Any]]:
    first = json.loads(FIRST_TWO.read_text(encoding="utf-8"))
    rows = {str(row["id"]): row for row in first["cases"]}
    if "295" in rows and ARIA_295.is_file():
        default_attempt = rows["295"]
        explicit = json.loads(ARIA_295.read_text(encoding="utf-8"))
        explicit["attempt_policy"] = "explicit case-scoped --include-aria-hidden after screenshot confirmed body visible beneath provider consent overlay"
        explicit["default_attempt_receipt"] = default_attempt
        rows["295"] = explicit
    return rows


def save_summary(rows: dict[str, dict[str, Any]], contracts: dict[str, Any], pin: dict[str, Any]) -> None:
    ordered = [str(cid) for cid in contracts["original_remaining_ids"]]
    actual_ids = list(rows)
    if set(actual_ids) != set(ordered):
        missing, extra = sorted(set(ordered) - set(actual_ids)), sorted(set(actual_ids) - set(ordered))
        raise RuntimeError(f"sweep result ID mismatch; missing={missing}, extra={extra}")
    result = {
        "schema": 2,
        "scope": "public exact-original-URL rendered sweep; semantic closure requires the separately pinned contracts",
        "original_count": contracts["original_count"],
        "original_remaining_count": contracts["original_remaining_count"],
        "original_remaining_ids": ordered,
        "action_budget": ACTION_BUDGET,
        "timeout_seconds": TIMEOUT_SECONDS,
        "maximum_browser_processes": MAX_BROWSERS,
        "pin": {
            "binary_sha256": pin["binary"]["sha256"],
            "source_set_sha256": pin["source"]["source_set_sha256"],
            "source_archive_sha256": pin["source_archive_sha256"],
        },
        "cases": [rows[cid] for cid in ordered],
    }
    (OUT / "results.json").write_text(json.dumps(result, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


async def main() -> None:
    contracts = json.loads(CONTRACTS.read_text(encoding="utf-8"))
    pin = json.loads(PIN_FILE.read_text(encoding="utf-8"))
    raw_binary = BINARY.read_bytes()
    if len(raw_binary) != pin["binary"]["bytes"] or digest(raw_binary) != pin["binary"]["sha256"]:
        raise RuntimeError("pinned executable size or hash changed")
    existing = load_first_two(contracts, pin)
    pending = [case for case in contracts["cases"] if str(case["id"]) not in existing]
    semaphore = asyncio.Semaphore(MAX_BROWSERS)
    tasks = [asyncio.create_task(run_case(case, pin, semaphore)) for case in pending]
    done = 0
    for task in asyncio.as_completed(tasks):
        row = await task
        existing[str(row["id"])] = row
        done += 1
        save_summary(existing, contracts, pin)
        print(json.dumps({
            "completed": done,
            "remaining": len(pending) - done,
            "id": row["id"],
            "exit_code": row["exit_code"],
            "state": row["snapshot_state"],
            "final_url": row["final_url"],
            "markdown_bytes": row["markdown_bytes"],
        }, ensure_ascii=False), flush=True)
    save_summary(existing, contracts, pin)


if __name__ == "__main__":
    asyncio.run(main())
