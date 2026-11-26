#!/usr/bin/env python3
"""Run the axe-core bench: webfold's port against axe-core 4.14.0, rule by rule.

  python3 run_bench.py [--out results/<UTC date>] [--rules 'image-alt,button-name']
                       [--skip-axe] [--skip-webfold] [--timeout 120]

One fixture server serves every fixture page over plain HTTP on 127.0.0.1. Each tool loads each
page once: axe-core in one Chromium session (the node runner takes the whole list of pages),
webfold in one process per page (the port's runner takes one URL). Every run is measured the
way the sibling benchmarks measure theirs (wall, CPU, peak RSS), and every run is written to
the results file as soon as it finishes.

The results file holds, per page, every rule's verdict from both tools. The report is rendered
from it alone (analysis.render_report).
"""
from __future__ import annotations

import argparse
import gzip
import json
import os
import platform
import subprocess
import sys
import tempfile
import time
import urllib.parse
from datetime import datetime, timezone
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
SIBLING = BENCH_DIR.parent / "seo-audit-bench"
sys.path.append(str(SIBLING))  # appended, never inserted: the sibling has modules that would shadow ours
sys.path.insert(0, str(BENCH_DIR))

from tools.common import run_measured  # noqa: E402  (sibling benchmark, reused by import)

import adapters  # noqa: E402
import analysis  # noqa: E402
import gen_fixtures  # noqa: E402
from fixture_server import serve_fixture  # noqa: E402

FIXTURES = BENCH_DIR / "fixtures"
TOOLS = ["axe", "webfold"]


def utc_now() -> str:
    return datetime.now(timezone.utc).isoformat(timespec="seconds")


def load_average() -> str:
    try:
        return " ".join(Path("/proc/loadavg").read_text().split()[:3])
    except OSError:
        return "n/a"


def machine() -> dict:
    mem_kb = None
    try:
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal:"):
                mem_kb = int(line.split()[1])
                break
    except OSError:
        pass
    return {"platform": platform.platform(), "cpu_count": os.cpu_count(),
            "memory_gb": round(mem_kb / 1024 / 1024, 1) if mem_kb else None}


def child_env() -> dict:
    """The environment of the tool children: loopback off the proxy, nothing else changed."""
    env = dict(os.environ)
    env["NO_PROXY"] = "127.0.0.1,localhost"
    env["no_proxy"] = env["NO_PROXY"]
    env["NO_COLOR"] = "1"
    return env


def write_results(out: Path, results: dict) -> None:
    """The results file, gzipped: the sibling benches commit theirs the same way."""
    path = out / "results.json.gz"
    tmp = out / "results.json.gz.tmp"
    with gzip.open(tmp, "wt", encoding="utf-8") as handle:
        json.dump(results, handle, indent=1, sort_keys=True)
        handle.write("\n")
    os.replace(tmp, path)


def build_note(path: str) -> str:
    """The note that says how the webfold runner was built: one line, from a file."""
    try:
        return Path(path).read_text(encoding="utf-8").strip().replace("\n", " ")
    except OSError:
        return ""


def page_request_counts(entries: list[dict]) -> tuple[dict[str, int], int]:
    """How many times each fixture page was requested, and how many requests there were.

    The bench's rule is one page request per fixture per tool: this counts what the fixture
    server actually served, so the claim in the report is measured and not asserted.
    """
    counts: dict[str, int] = {}
    for entry in entries:
        path = urllib.parse.urlsplit(entry.get("path", "")).path
        parts = [part for part in path.split("/") if part]
        if not parts:
            continue
        name = parts[0]
        if path in (f"/{name}", f"/{name}/", f"/{name}/index.html"):
            counts[name] = counts.get(name, 0) + 1
    return counts, len(entries)


def run_axe(pages: list[tuple[str, str]], rules: list[str], out: Path, timeout: int) -> dict:
    """axe-core over every page: one Chromium session, one page load per page."""
    with tempfile.TemporaryDirectory() as tmp:
        jobs_file = Path(tmp) / "jobs.json"
        out_file = Path(tmp) / "axe.json"
        jobs_file.write_text(json.dumps({"rules": rules,
                                         "jobs": [{"name": name, "url": url} for name, url in pages]}),
                             encoding="utf-8")
        cmd = adapters.axe_command(jobs_file, out_file)
        run_dir = out / "raw" / "axe"
        run_dir.mkdir(parents=True, exist_ok=True)
        measured = run_measured(cmd, run_dir, run_dir / "stdout.txt", run_dir / "stderr.txt",
                                env=child_env(), timeout=timeout)
        if measured.get("exit_code") != 0 or not out_file.exists():
            err = (run_dir / "stderr.txt").read_text(encoding="utf-8", errors="replace")[-800:]
            raise RuntimeError(f"the axe-core run failed (exit {measured.get('exit_code')}): {err}")
        payload = json.loads(out_file.read_text(encoding="utf-8"))
    return {"summary": adapters.axe_summary(payload), "version": payload.get("axe_version"),
            "chrome": payload.get("chrome"), "measured": measured}


def run_webfold(binary: str, pages: list[tuple[str, str]], out: Path, timeout: int) -> tuple[dict, list]:
    """webfold's port over every page: one process per page."""
    summary: dict[str, dict] = {}
    runs: list[dict] = []
    for name, url in pages:
        run_dir = out / "raw" / "webfold" / name
        run_dir.mkdir(parents=True, exist_ok=True)
        result_file = run_dir / "axe.json"
        cmd = adapters.webfold_command(binary, url, result_file)
        measured = run_measured(cmd, run_dir, run_dir / "stdout.txt", run_dir / "stderr.txt",
                                env=child_env(), timeout=timeout)
        record = {"tool": "webfold", "page": name, "url": url, "ok": False, "error": None,
                  "exit_code": measured.get("exit_code"), "timed_out": bool(measured.get("timed_out")),
                  "wall_s": measured.get("wall_s"), "cpu_s": measured.get("cpu_s"),
                  "peak_rss_mb": measured.get("peak_rss_mb")}
        if measured.get("spawn_error"):
            record["error"] = measured["spawn_error"]
        elif measured.get("timed_out"):
            record["error"] = f"timed out after {timeout} s"
        elif measured.get("exit_code") != 0:
            err = (run_dir / "stderr.txt").read_text(encoding="utf-8", errors="replace")[-400:]
            record["error"] = f"exit {measured.get('exit_code')}: {err}"
        elif not result_file.exists():
            record["error"] = "no output file written"
        else:
            try:
                payload = json.loads(result_file.read_text(encoding="utf-8"))
                summary[name] = adapters.webfold_summary(payload)
                record["ok"] = True
                record["version"] = payload.get("version")
            except (OSError, json.JSONDecodeError, UnicodeDecodeError) as exc:
                record["error"] = f"unparseable output: {type(exc).__name__}: {exc}"
        runs.append(record)
    return summary, runs


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__,
                                 formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--out", default=None, help="output directory (default results/<UTC date>)")
    ap.add_argument("--rules", default="", help="comma separated rule ids (default: every rule)")
    ap.add_argument("--skip-axe", action="store_true", help="do not run axe-core")
    ap.add_argument("--skip-webfold", action="store_true", help="do not run webfold")
    ap.add_argument("--timeout", type=int, default=120)
    ap.add_argument("--webfold-build-file", default=str(BENCH_DIR / "webfold-build.txt"),
                    help="the file that says how the webfold runner was built")
    ap.add_argument("--render", default=None,
                    help="render the report of a results directory again, and run nothing")
    args = ap.parse_args(argv)

    if args.render:
        # The report is a function of the results file alone: render it again from it.
        directory = Path(args.render)
        with gzip.open(directory / "results.json.gz", "rt", encoding="utf-8") as handle:
            results = json.load(handle)
        (directory / "report.md").write_text(analysis.render_report(results), encoding="utf-8")
        print(f"wrote {directory / 'report.md'}", flush=True)
        return 0

    if not (FIXTURES / "ground_truth.json").exists():
        gen_fixtures.generate(FIXTURES)
    truth = json.loads((FIXTURES / "ground_truth.json").read_text(encoding="utf-8"))
    wanted = [r.strip() for r in args.rules.split(",") if r.strip()]
    rules = [r for r in truth["rules"] if not wanted or r in wanted]
    if not rules:
        ap.error("no rule matches --rules")

    date = datetime.now(timezone.utc).strftime("%Y-%m-%d")
    out = (Path(args.out) if args.out else BENCH_DIR / "results" / date).resolve()
    out.mkdir(parents=True, exist_ok=True)

    tools = adapters.tools_present()
    binary = None
    if not args.skip_webfold:
        binary = adapters.select_webfold_binary()
        print(f"webfold runner: {binary['path']} ({binary['profile']}, "
              f"sha256 {binary['sha256'][:16]}…)", flush=True)
    if not args.skip_axe:
        if not tools.get("axe_core") or not tools.get("browser_driver"):
            ap.error(f"the axe-core tools are missing under {adapters.TOOLS_DIR}: run "
                     f"`npm install --prefix {adapters.TOOLS_DIR} "
                     f"{' '.join(adapters.NPM_PACKAGES)}`")
        print(f"axe-core: {tools.get('axe_core_version')} in {tools.get('node')}, "
              f"driver {tools.get('browser_driver')}", flush=True)

    meta = {
        "date_utc": utc_now(),
        "axe_version": adapters.AXE_VERSION,
        "tools": tools,
        "machine": machine(),
        "load_average": {"start": load_average()},
        "transport": "plain HTTP on 127.0.0.1; one fixture server for every page",
        "rule_count": len(rules),
    }
    results: dict = {"schema": 1, "meta": meta, "ground_truth": truth, "pages": {}, "runs": []}

    with serve_fixture(FIXTURES) as server:
        pages = [(name, f"{server.base}/{name}/") for name in sorted(truth["sites"])
                 if truth["sites"][name]["rule"] in rules]
        requests = {"pages": len(pages)}
        if not args.skip_axe:
            started = time.monotonic()
            mark = len(server.request_log)
            axe = run_axe(pages, rules, out, args.timeout)
            counts, total = page_request_counts(server.request_log[mark:])
            requests["axe"] = {"page_requests": sum(counts.values()), "requests": total,
                               "per_page": counts}
            meta["axe"] = {"version": axe["version"], "chrome": axe["chrome"],
                           "measured": axe["measured"], "wall_s": round(time.monotonic() - started, 3)}
            for name, page in axe["summary"].items():
                results["pages"].setdefault(name, {})["axe_all"] = page
            results["runs"].append({"tool": "axe", "pages": len(pages), "ok": True,
                                    "wall_s": axe["measured"].get("wall_s"),
                                    "cpu_s": axe["measured"].get("cpu_s"),
                                    "peak_rss_mb": axe["measured"].get("peak_rss_mb")})
            write_results(out, results)
            print(f"axe-core: {len(pages)} pages in {meta['axe']['wall_s']} s, "
                  f"{requests['axe']['page_requests']} page requests", flush=True)
        if not args.skip_webfold:
            started = time.monotonic()
            mark = len(server.request_log)
            webfold, runs = run_webfold(binary["path"], pages, out, args.timeout)
            counts, total = page_request_counts(server.request_log[mark:])
            requests["webfold"] = {"page_requests": sum(counts.values()), "requests": total,
                                   "per_page": counts}
            meta["webfold"] = {"binary": binary,
                               "command": "axe_dump <url> --output <file>",
                               "build": build_note(args.webfold_build_file),
                               "wall_s": round(time.monotonic() - started, 3)}
            for name, page in webfold.items():
                results["pages"].setdefault(name, {})["webfold_all"] = page
            results["runs"].extend(runs)
            write_results(out, results)
            failed = [r for r in runs if not r["ok"]]
            print(f"webfold: {len(pages)} pages in {meta['webfold']['wall_s']} s, "
                  f"{len(failed)} failed, {requests['webfold']['page_requests']} page requests",
                  flush=True)
            for record in failed[:5]:
                print(f"  {record['page']}: {record['error']}", flush=True)
        meta["requests"] = requests

    # The rule each page belongs to, and what each tool said about that rule on that page.
    for name, page in results["pages"].items():
        info = truth["sites"].get(name, {})
        page["rule"] = info.get("rule")
        page["kind"] = info.get("kind")
    meta["load_average"]["end"] = load_average()
    write_results(out, results)
    (out / "report.md").write_text(analysis.render_report(results), encoding="utf-8")
    print(f"wrote {out / 'results.json.gz'} and {out / 'report.md'}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
