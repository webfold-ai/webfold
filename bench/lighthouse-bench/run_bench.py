#!/usr/bin/env python3
"""Run the Lighthouse benchmark: webfold's `lighthouse` subcommand against Google Lighthouse 13.6.0.

  python3 run_bench.py [--runs 3] [--sites 'perf-*'] [--tools webfold,lighthouse]
                       [--form-factor mobile|desktop] [--out results/<UTC date>] [--timeout 180]

Each site is served by fixture_server.serve_site (the sibling benchmark's FixtureServer, plus delays, a
second origin and the uncompressed option) on plain HTTP on 127.0.0.1 (no certificate is involved). For every site and tool, N runs are measured with the sibling's run_measured plus a /proc
tree sampler (measure.py). Every run is written to results.json as soon as it finishes. When all runs are
done, report.md is rendered from results.json alone (analysis.render_report).

Before the runs, Lighthouse is started once on the control page. If that fails with the default Chromium
flags, the fallback flags are tried; the flags that work are used for every run and recorded.
"""
from __future__ import annotations

import argparse
import fnmatch
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
from datetime import datetime, timezone
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
SIBLING = BENCH_DIR.parent / "seo-audit-bench"
# Append, never insert at 0: the sibling has modules with names that would shadow ours.
sys.path.append(str(SIBLING))
sys.path.insert(0, str(BENCH_DIR))

from tools.common import run_measured  # noqa: E402  (sibling benchmark, reused by import)

import adapters  # noqa: E402
from fixture_server import serve_site  # noqa: E402
import analysis  # noqa: E402
import gen_fixtures  # noqa: E402
from measure import TreeSampler, kill_lighthouse_chrome  # noqa: E402

FIXTURES = BENCH_DIR / "fixtures"
TOOLS = ["webfold", "lighthouse"]
TOOL_LABEL = {"webfold": "webfold", "lighthouse": "Google Lighthouse"}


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


def tool_env(chrome: str | None = None) -> dict:
    """Environment for the tool children: the parent's, plus loopback kept off the sandbox proxy.

    No certificate variable is set (the fixtures are plain HTTP) and no verification is changed.
    """
    env = dict(os.environ)
    env["NO_PROXY"] = "127.0.0.1,localhost"
    env["no_proxy"] = env["NO_PROXY"]
    env.setdefault("PLAYWRIGHT_BROWSERS_PATH", "/opt/pw-browsers")
    env["NO_COLOR"] = "1"
    if chrome:
        env["CHROME_PATH"] = chrome
    return env


def git_rev(repo: str = "/home/user/webfold") -> str:
    try:
        return subprocess.run(["git", "-C", repo, "rev-parse", "--short", "HEAD"], capture_output=True,
                              text=True, timeout=30).stdout.strip() or "unknown"
    except (OSError, subprocess.TimeoutExpired):
        return "unknown"


def measured(cmd: list[str], run_dir: Path, env: dict, timeout: int, is_lighthouse: bool) -> dict:
    """run_measured (wall, wait4 CPU and RSS) plus the /proc tree sampler."""
    sampler = TreeSampler().start()
    try:
        res = run_measured(cmd, run_dir, run_dir / "stdout.txt", run_dir / "stderr.txt", env=env, timeout=timeout)
    finally:
        tree = sampler.stop()
        if is_lighthouse:
            kill_lighthouse_chrome()
    res.update(tree)
    return res


def tail(path: Path, limit: int = 1200) -> str:
    try:
        return path.read_bytes()[-limit:].decode("utf-8", "replace").strip()
    except OSError:
        return ""


def one_run(tool: str, site: str, run_no: int, url: str, form_factor: str, out: Path, env: dict,
            timeout: int, webfold_bin: str | None, lh_node: str, lh_flags: str) -> dict:
    run_dir = out / "raw" / tool / site / f"run{run_no}"
    if run_dir.exists():
        shutil.rmtree(run_dir)
    run_dir.mkdir(parents=True)
    lhr_path = run_dir / f"{tool}-lhr.json"
    if tool == "webfold":
        cmd = adapters.webfold_command(webfold_bin, url, form_factor, lhr_path)
    else:
        cmd = adapters.lighthouse_command(lh_node, url, form_factor, lhr_path, lh_flags)
    m = measured(cmd, run_dir, env, timeout, is_lighthouse=(tool == "lighthouse"))
    rec = {"tool": tool, "site": site, "run": run_no, "ok": False, "error": None,
           "exit_code": m.get("exit_code"), "timed_out": bool(m.get("timed_out")),
           "wall_s": m.get("wall_s"), "cpu_s": m.get("cpu_s"), "peak_rss_mb": m.get("peak_rss_mb"),
           "tree_peak_rss_mb": m.get("tree_peak_rss_mb"), "tree_cpu_s": m.get("tree_cpu_s"),
           "tree_max_procs": m.get("tree_max_procs"), "tree_samples": m.get("tree_samples"),
           "raw_path": str(lhr_path.relative_to(out)) if lhr_path.exists() else None,
           "categories": {}, "audits": {}}
    if m.get("spawn_error"):
        rec["error"] = m["spawn_error"]
    elif m.get("timed_out"):
        rec["error"] = f"timed out after {timeout} s"
    elif m.get("exit_code") != 0:
        rec["error"] = f"exit {m.get('exit_code')}: {tail(run_dir / 'stderr.txt') or tail(run_dir / 'stdout.txt')}"
    elif not lhr_path.exists():
        rec["error"] = "no output file written"
    else:
        try:
            lhr = json.loads(lhr_path.read_text(encoding="utf-8"))
            summary = adapters.lhr_summary(lhr)
            if not summary["categories"]:
                rec["error"] = "output has no categories"
            else:
                rec.update({k: summary[k] for k in ("categories", "audits", "lighthouse_version",
                                                    "user_agent", "fetch_time", "form_factor")})
                rec["audit_refs"] = summary["audit_refs"]
                rec["ok"] = True
        except (OSError, json.JSONDecodeError, UnicodeDecodeError, KeyError, TypeError) as exc:
            rec["error"] = f"unparseable output: {type(exc).__name__}: {exc}"
    return rec


def probe_lighthouse(node: str, chrome: str, form_factor: str, out: Path, timeout: int) -> tuple[str, str]:
    """Start Lighthouse once on the control page. Returns (flags that worked, error text of the first try)."""
    first_error = ""
    with serve_site(FIXTURES / "control") as srv:
        url = srv.base + "/"
        for flags in (adapters.LH_CHROME_FLAGS, adapters.LH_CHROME_FLAGS_FALLBACK):
            probe_dir = out / "raw" / "probe" / ("default" if flags == adapters.LH_CHROME_FLAGS else "fallback")
            if probe_dir.exists():
                shutil.rmtree(probe_dir)
            probe_dir.mkdir(parents=True)
            lhr_path = probe_dir / "lighthouse-lhr.json"
            cmd = adapters.lighthouse_command(node, url, form_factor, lhr_path, flags)
            m = measured(cmd, probe_dir, tool_env(chrome), timeout, is_lighthouse=True)
            ok = m.get("exit_code") == 0 and lhr_path.exists()
            if ok:
                return flags, first_error
            err = (f"timed out after {timeout} s" if m.get("timed_out")
                   else f"exit {m.get('exit_code')}: {tail(probe_dir / 'stderr.txt', 600) or tail(probe_dir / 'stdout.txt', 600)}")
            first_error = first_error or f"flags `{flags}`: {err}"
    raise RuntimeError(f"Lighthouse could not start Chromium with either flag set: {first_error}")


def write_results(out: Path, results: dict) -> None:
    tmp = out / "results.json.tmp"
    tmp.write_text(json.dumps(results, indent=1, sort_keys=True) + "\n", encoding="utf-8")
    os.replace(tmp, out / "results.json")


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--sites", default="*", help="glob over fixture site names, e.g. 'perf-*'")
    ap.add_argument("--tools", default=",".join(TOOLS))
    ap.add_argument("--form-factor", default="mobile", choices=["mobile", "desktop"])
    ap.add_argument("--out", default=None, help="output directory (default results/<UTC date>)")
    ap.add_argument("--timeout", type=int, default=180)
    args = ap.parse_args(argv)

    tools = [t for t in args.tools.split(",") if t]
    for t in tools:
        if t not in TOOLS:
            ap.error(f"unknown tool {t}")
    date = datetime.now(timezone.utc).strftime("%Y-%m-%d")
    out = (Path(args.out) if args.out else BENCH_DIR / "results" / date).resolve()
    out.mkdir(parents=True, exist_ok=True)

    if not (FIXTURES / "ground_truth.json").exists():
        gen_fixtures.generate(FIXTURES)
    truth = json.loads((FIXTURES / "ground_truth.json").read_text(encoding="utf-8"))
    sites = sorted(s for s in truth["sites"] if fnmatch.fnmatch(s, args.sites))
    if not sites:
        ap.error(f"no fixture matches {args.sites!r}")

    meta: dict = {"date_utc": utc_now(), "runs": args.runs, "form_factor": args.form_factor,
                  "tools": tools, "sites": sites, "machine": machine(),
                  "load_average": {"start": load_average()},
                  "transport": "plain HTTP on 127.0.0.1; heavy sites with third-party/ also have a second origin "
                               "on another 127.0.0.1 port (__ORIGIN2__)"}
    results: dict = {"schema": 1, "meta": meta, "ground_truth": truth, "runs": [], "audit_refs": {}}

    wf_binary = None
    if "webfold" in tools:
        wf_binary = adapters.select_webfold_binary()
        meta["webfold"] = {"binary": wf_binary, "command": "webfold-seo-bench lighthouse <url> --output json "
                           "--quiet --form-factor <ff> --output-path <file>",
                           "repo_rev": git_rev()}
    if "lighthouse" in tools:
        chrome = adapters.chrome_path()
        node = shutil.which("node") or "node"
        meta["lighthouse"] = {"version": adapters.lighthouse_version(), "node": subprocess.run(
            [node, "--version"], capture_output=True, text=True).stdout.strip(), "chrome_path": chrome,
            "chrome_version": adapters.chrome_version(chrome), "chrome_flags": adapters.LH_CHROME_FLAGS,
            "npm_package": "lighthouse@13.6.0 under bench/lighthouse-bench/.tools"}
        flags, first_error = probe_lighthouse(node, chrome, args.form_factor, out, args.timeout)
        meta["lighthouse"]["chrome_flags_used"] = flags
        if first_error:
            meta["lighthouse"]["first_attempt_error"] = first_error
        print(f"Lighthouse started Chromium with flags: {flags}", flush=True)

    write_results(out, results)
    for site in sites:
        site_dir = FIXTURES / site
        print(f"{site}", flush=True)
        for tool in tools:
            env = tool_env(meta.get("lighthouse", {}).get("chrome_path")) if tool == "lighthouse" else tool_env()
            with serve_site(site_dir) as srv:
                url = srv.base + truth["sites"][site]["start_path"]
                for r in range(1, args.runs + 1):
                    mark = srv.mark()
                    rec = one_run(tool, site, r, url, args.form_factor, out, env, args.timeout,
                                  wf_binary and wf_binary["path"], "node",
                                  meta.get("lighthouse", {}).get("chrome_flags_used", ""))
                    rec["served"] = srv.served_since(mark)
                    results["runs"].append(rec)
                    status = "ok" if rec["ok"] else "FAILED"
                    print(f"  {tool:11s} run {r}: {status} wall={rec['wall_s']}s "
                          f"tree_rss={rec['tree_peak_rss_mb']}MB" + (f" error={rec['error'][:200]}" if rec["error"] else ""),
                          flush=True)
                    write_results(out, results)

    for tool in tools:
        first_ok = next((r for r in results["runs"] if r["tool"] == tool and r.get("ok")), None)
        if first_ok:
            results["audit_refs"][tool] = first_ok["audit_refs"]
    for run in results["runs"]:
        run.pop("audit_refs", None)
    meta["load_average"]["end"] = load_average()
    if wf_binary:
        meta["webfold"]["binary_end"] = adapters.binary_provenance(wf_binary["path"])
        first_ok = next((r for r in results["runs"] if r["tool"] == "webfold" and r.get("ok")), None)
        meta["webfold"]["version"] = (f"LHR lighthouseVersion {first_ok['lighthouse_version']}"
                                      if first_ok else "no successful run")
        meta["webfold"]["repo_rev_at_end"] = git_rev()
    write_results(out, results)
    (out / "report.md").write_text(analysis.render_report(results), encoding="utf-8")
    print(f"wrote {out / 'results.json'} and {out / 'report.md'}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
