#!/usr/bin/env python3
"""Run the SEO audit benchmark: each tool against each fixture site, N runs, then score and report.

  python3 run_bench.py [--tools webfold,seomator,squirrel] [--sites 'site-*'] [--runs 3]
                       [--max-pages 200] [--out results/<UTC date>]

For every (tool, site) pair the fixture server is started on a free port, the tool runs N times against
the site's index, and the server is stopped. Each run is recorded (metrics, findings, server request
count), scored against fixtures/ground_truth.json, and aggregated per tool.
"""
from __future__ import annotations

import argparse
import fnmatch
import importlib
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
from datetime import datetime, timezone
from pathlib import Path

BENCH_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(BENCH_DIR))

import mapping  # noqa: E402
import scoring  # noqa: E402
from serve import FixtureServer  # noqa: E402

FIXTURES = BENCH_DIR / "fixtures"
TOOL_MODULES = {
    "webfold": "tools.webfold",
    "seomator": "tools.seomator",
    "squirrel": "tools.squirrel",
    "isagentready": "tools.isagentready",
}
TOOL_LABEL = {
    "webfold": "webfold",
    "seomator": "SEOmator",
    "squirrel": "squirrelscan",
    "isagentready": "is-agent-ready",
}
TOOL_ORDER = ["webfold", "seomator", "squirrel", "isagentready"]


def _version(cmd: list[str]) -> str:
    try:
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=60, env={**os.environ, "NO_COLOR": "1"})
        text = (proc.stdout or proc.stderr).strip().splitlines()
        return text[0] if text else f"exit {proc.returncode}"
    except (OSError, subprocess.TimeoutExpired) as exc:
        return f"unavailable: {type(exc).__name__}: {exc}"


def _webfold_version(binary: str) -> str:
    """The dev binary has no --version flag, so report the binary path and the repository revision."""
    if not binary or not os.path.isfile(binary):
        return "WEBFOLD_BIN not set or missing"
    repo_root = os.environ.get("WEBFOLD_REPO") or str(BENCH_DIR.parent.parent)
    try:
        rev = subprocess.run(["git", "-C", repo_root, "rev-parse", "--short", "HEAD"],
                             capture_output=True, text=True, timeout=30).stdout.strip() or "unknown rev"
    except (OSError, subprocess.TimeoutExpired):
        rev = "unknown rev"
    return f"{Path(binary).name} built from webfold {rev}"


def environment() -> dict:
    mem_kb = None
    try:
        for line in Path("/proc/meminfo").read_text().splitlines():
            if line.startswith("MemTotal:"):
                mem_kb = int(line.split()[1])
                break
    except OSError:
        pass
    webfold_bin = os.environ.get("WEBFOLD_BIN", "")
    iar_bin = os.environ.get("ISAGENTREADY_BIN", "")
    return {
        "date_utc": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "platform": platform.platform(),
        "python": platform.python_version(),
        "node": _version(["node", "--version"]),
        "cpu_count": os.cpu_count(),
        "memory_gb": round(mem_kb / 1024 / 1024, 1) if mem_kb else None,
        "tool_versions": {
            "seomator": _version([str(BENCH_DIR / ".tools/node_modules/.bin/seomator"), "--version"]),
            "squirrel": _version([str(BENCH_DIR / ".tools/node_modules/.bin/squirrel"), "--version"]),
            "webfold": _webfold_version(webfold_bin),
            "isagentready": _version([iar_bin, "--version"]) if iar_bin else "ISAGENTREADY_BIN not set",
        },
    }


REFERENCE_SITE = "reference-library"


def html_page_count(site_dir: Path) -> int:
    return sum(1 for _ in site_dir.rglob("*.html"))


def run_tool_on_site(tool: str, site_name: str, site_dir: Path, runs: int, max_pages: int, raw_root: Path,
                     tls: bool = True, alt_base: str | None = None) -> list[dict]:
    adapter = importlib.import_module(TOOL_MODULES[tool])
    # Over https, a companion server answers plain http from the same directory, so an
    # https-to-http redirect planted in a fixture has a target that resolves (the __HTTP_BASE__
    # token, Orca item 782). A tool already served over http is its own companion.
    if tls:
        with FixtureServer(site_dir, port=0, tls=False, alt_base=alt_base).start() as companion, \
                FixtureServer(site_dir, port=0, tls=True, alt_base=alt_base,
                              http_base=companion.base).start() as server:
            return measured_runs(adapter, tool, site_name, runs, max_pages, raw_root, server, companion)
    with FixtureServer(site_dir, port=0, tls=False, alt_base=alt_base).start() as server:
        server.http_base = server.base
        return measured_runs(adapter, tool, site_name, runs, max_pages, raw_root, server)


def request_count(*servers: FixtureServer) -> int:
    """Requests received by every server of a (tool, site) pair: the fixture server and, over https,
    the plain-http companion an https-to-http redirect reaches (Orca item 782 review)."""
    return sum(s.stats()["requests"] for s in servers if s is not None)


def measured_runs(adapter, tool: str, site_name: str, runs: int, max_pages: int, raw_root: Path,
                  server: FixtureServer, companion: FixtureServer | None = None) -> list[dict]:
    records: list[dict] = []
    for r in range(1, runs + 1):
        run_dir = raw_root / tool / site_name / f"run{r}"
        if run_dir.exists():
            shutil.rmtree(run_dir)
        before = request_count(server, companion)
        res = adapter.run(server.base + "/", max_pages, run_dir)
        requests = request_count(server, companion) - before
        catalogue: list[str] = []
        if res.get("ok") and tool in ("seomator", "squirrel", "isagentready") and res.get("raw_path"):
            catalogue = sorted(mapping.catalogue_from_raw(tool, *raw_documents(tool, res["raw_path"])))
        rec = {
            "tool": tool,
            "site": site_name,
            "run": r,
            "ok": bool(res.get("ok")),
            "exit_code": res.get("exit_code"),
            "wall_s": res.get("wall_s"),
            "cpu_s": res.get("cpu_s"),
            "peak_rss_mb": res.get("peak_rss_mb"),
            "tree_peak_rss_mb": res.get("tree_peak_rss_mb"),
            "tree_max_procs": res.get("tree_max_procs"),
            "timed_out": res.get("timed_out"),
            "pages_audited": res.get("pages_audited"),
            "requests": requests,
            "error": res.get("error"),
            "raw_path": res.get("raw_path"),
            "findings": res.get("findings", []),
            "finding_count": len(res.get("findings", [])),
            "catalogue": catalogue,
        }
        records.append(rec)
        status = "ok" if rec["ok"] else "FAILED"
        print(f"  {tool:9s} {site_name:34s} run {r}: {status} wall={rec['wall_s']}s "
              f"findings={rec['finding_count']} requests={requests}", flush=True)
        if rec["error"]:
            print(f"      error: {str(rec['error'])[:300]}", flush=True)
    return records


def raw_documents(tool: str, raw_path: str) -> tuple[dict, dict | None]:
    """(the default raw document, the second document a two-invocation tool writes beside it).

    is-agent-ready's categories audit (--seo --aeo --geo) lands at <raw>.categories.json; its rule
    catalogue is read from both documents together.
    """
    raw = json.loads(Path(raw_path).read_text(encoding="utf-8"))
    second = None
    if tool == "isagentready":
        second_path = Path(raw_path).with_name("isagentready-raw.categories.json")
        if second_path.is_file():
            second = json.loads(second_path.read_text(encoding="utf-8"))
    return raw, second


def record_catalogue(tool: str, rec: dict) -> set[str]:
    """The tool's rule catalogue for one record: as stored at run time, else re-read from its raw output.

    Records scored before is-agent-ready had a catalogue (Orca item 782 review) carry an empty list;
    a re-score derives it from the raw documents the run left beside the record.
    """
    stored = set(rec.get("catalogue") or [])
    if stored or not rec.get("raw_path") or not Path(rec["raw_path"]).is_file():
        return stored
    try:
        return set(mapping.catalogue_from_raw(tool, *raw_documents(tool, rec["raw_path"])))
    except (OSError, ValueError):
        return stored


def fmt(v, digits=3, pct=False):
    if v is None:
        return "n/a"
    if pct:
        return f"{v * 100:.1f}%"
    if isinstance(v, float):
        return f"{v:.{digits}f}"
    return str(v)


def build_report(meta: dict, aggregates: dict, tools: list[str], truth_sites: dict, defects: list[dict],
                 baseline: dict | None = None) -> str:
    lines: list[str] = []
    w = lines.append
    w(f"# SEO audit benchmark report ({meta['date_utc'][:10]})")
    w("")
    w("Generated by `run_bench.py`. Numbers come from the runs in `results.json`; nothing here is hand-edited.")
    w("")
    w("## Environment")
    w("")
    w(f"- Date (UTC): {meta['date_utc']}")
    w(f"- Platform: {meta['platform']}; Python {meta['python']}; Node {meta['node']}")
    w(f"- CPUs: {meta['cpu_count']}; memory: {meta['memory_gb']} GB")
    for t in TOOL_ORDER:
        if t in meta["tool_versions"]:
            w(f"- {TOOL_LABEL[t]} version: `{meta['tool_versions'][t]}`")
    w(f"- Runs per (tool, site): {meta['runs']}; max pages: {meta['max_pages']}; sites: {', '.join(meta['sites'])}")
    w(f"- Fixture origin: {meta.get('origin', 'https')} on 127.0.0.1" + (" (plain http: different-origin configuration, see Limits)" if meta.get('origin') == 'http' else ""))
    for tool, proto in (meta.get("origin_by_tool") or {}).items():
        if tool in tools:
            w(f"- {TOOL_LABEL.get(tool, tool)} ran over plain {proto} against an http reference server (see Limits)")
    w("")
    w("## Summary")
    w("")
    head = "| Metric | " + " | ".join(TOOL_LABEL[t] for t in tools) + " |"
    w(head)
    w("|---" * (len(tools) + 1) + "|")

    def row(label, key, pct=False, digits=3, suffix=""):
        cells = []
        for t in tools:
            a = aggregates.get(t, {})
            v = a.get(key)
            if a.get("ok_runs", 0) == 0 and key not in ("success_rate",):
                cells.append("not measured")
            else:
                cells.append(fmt(v, digits, pct) + suffix)
        w(f"| {label} | " + " | ".join(cells) + " |")

    row("Success rate (runs ok / runs)", "success_rate", pct=True)
    row("recall_all (all planted defects)", "recall_all", pct=True)
    row("Planted pairs the tool claims (recall_claimed is over these)", "claimed_pairs_per_run", digits=0)
    row("recall_claimed (defects the tool has a rule for)", "recall_claimed", pct=True)
    row("Clean-page visits scored (clean pages the tool reported on)", "clean_pages_scored", digits=0)
    row("Clean pages not visited by the tool (out of the scored rates)", "clean_pages_unvisited", digits=0)
    row("Clean pages with any error or warning", "clean_page_fp_rate", pct=True)
    row("Clean pages with an error or warning outside the baseline", "clean_page_fp_rate_outside_baseline", pct=True)
    row("Precision on defect pages", "precision", pct=True)
    row("Median wall seconds (all sites)", "wall_median_s_all_sites", digits=2)
    row("Pages per second (pages-site)", "pages_per_s_pages_site", digits=2)
    row("Median peak RSS, MB (largest single process)", "peak_rss_mb_median", digits=1)
    row("Median peak RSS, MB (whole process tree, sampled)", "tree_peak_rss_mb_median", digits=1)
    row("Most processes alive at once (max over runs)", "tree_max_procs_max", digits=0)
    row("Median CPU seconds", "cpu_s_median", digits=2)
    w("")
    w("Definitions are in README.md. Clean-page FP counts error and warning findings only; info findings are")
    w("reported separately below. Precision excludes baseline noise, which is reported in the next table.")
    w("A detection of the site's own planted site-scope defect that lands on the root page is the detection,")
    w("not a clean-page false positive. A run whose tool audited fewer pages than the site has clean pages is")
    w("scored over the clean pages the tool reported on only; the rest are counted as not visited. Fixture")
    w("pages/s is given only for a full crawl of the fixture; audited pages/s is the tool's own pages over wall time.")
    w("")
    w("### Secondary numbers")
    w("")
    w("| Metric | " + " | ".join(TOOL_LABEL[t] for t in tools) + " |")
    w("|---" * (len(tools) + 1) + "|")
    row("Clean pages with a finding, pages-site", "clean_page_fp_rate_pages_site", pct=True)
    row("Clean pages with a finding, clean-site", "clean_page_fp_rate_clean_site", pct=True)
    row("Avg error/warning findings per clean page, all", "clean_pages_error_warning_per_page", digits=2)
    row("Avg error/warning findings per clean page, outside the baseline", "clean_pages_error_warning_outside_per_page", digits=2)
    row("Clean pages with an error or warning outside the baseline, pages-site", "clean_page_fp_rate_outside_baseline_pages_site", pct=True)
    row("Clean pages with an error or warning outside the baseline, clean-site", "clean_page_fp_rate_outside_baseline_clean_site", pct=True)
    row("Avg info findings per clean page", "clean_pages_info_per_page", digits=2)
    row("Baseline share of defect-page rules", "baseline_share", pct=True)
    row("Defect pages with no report at all (avg per run)", "defect_pages_silent", digits=1)
    row("Site-level error/warning findings per run", "site_level_error_warning_per_run", digits=1)
    w("")
    w("## Rules that fire on clean pages")
    w("")
    w("Share of clean pages (control, clean pages, clean site) on which each rule reports at least one finding, pooled over successful runs. These rules describe the stub pages, not planted defects; see Limits.")
    w("")
    for t in tools:
        freq = aggregates.get(t, {}).get("clean_rule_frequency", [])
        if aggregates.get(t, {}).get("ok_runs", 0) == 0:
            w(f"- {TOOL_LABEL[t]}: not measured")
            continue
        top = [f"`{f['rule']}` {f['share_of_clean_pages'] * 100:.0f}%" for f in freq[:20]]
        w(f"- {TOOL_LABEL[t]} ({len(freq)} rules in total): " + (", ".join(top) if top else "none"))
    w("")
    w("## Clean-page baseline (clean_baseline.json)")
    w("")
    w("Each baseline rule is a judgment made per tool (see README, \"Clean pages\"). The table gives its share of")
    w("clean-page visits, pooled over successful runs. A rule outside the baseline that fires on a clean page is")
    w("counted in the \"outside the baseline\" rate; defect-driven rules are never baselined.")
    w("")
    for t in tools:
        agg = aggregates.get(t, {})
        if agg.get("ok_runs", 0) == 0:
            continue
        visits = agg.get("clean_visits", 0)
        share = {f["rule"]: f["share_of_clean_pages"] for f in agg.get("clean_rule_frequency", [])}
        table = (baseline or {}).get(t, {})
        w(f"### {TOOL_LABEL[t]}: baseline ({len(table)} rules, {visits} clean-page visits)")
        w("")
        w("| Rule | Class | Share of clean visits | Reason |")
        w("|---|---|---|---|")
        for rule, entry in sorted(table.items()):
            fired = share.get(rule, 0.0) * visits
            w(f"| `{rule}` | {entry['class']} | {share.get(rule, 0.0) * 100:.1f}% ({fired:.0f}) | {entry['reason']} |")
        outside = [(f["rule"], f["share_of_clean_pages"]) for f in agg.get("clean_rule_frequency", [])
                   if f["rule"] not in table]
        w("")
        if outside:
            w("Error and warning rules outside the baseline that fire on clean pages (counted): " + ", ".join(
                f"`{r}` {sh * 100:.1f}% ({sh * visits:.0f})" for r, sh in outside) + ".")
        else:
            w("No rule outside the baseline fires on a clean page.")
        w("")
    w("## Per-site speed, requests and tool-reported pages")
    w("")
    w("| Site | Tool | Runs ok | Wall median s | Wall min-max s | Pages | Fixture pages/s (a full crawl) | Audited pages/s | Server requests (median, every server) | Tool pages audited | Peak RSS MB (median, largest process) | Tree peak RSS MB (median) | CPU s (median) |")
    w("|---|---|---|---|---|---|---|---|---|---|---|---|---|")
    site_names = sorted({s for t in tools for s in aggregates.get(t, {}).get("per_site", {})})
    for site in site_names:
        for t in tools:
            ps = aggregates.get(t, {}).get("per_site", {}).get(site)
            if not ps:
                continue
            w(f"| {site} | {TOOL_LABEL[t]} | {ps['runs_ok']} | {fmt(ps['wall_median_s'], 2)} | "
              f"{fmt(ps['wall_min_s'], 2)}-{fmt(ps['wall_max_s'], 2)} | {ps['pages']} | {fmt(ps['pages_per_s'], 2)} | "
              f"{fmt(ps.get('pages_per_s_audited'), 2)} | "
              f"{fmt(ps['requests_median'], 0)} | {fmt(ps['tool_pages_audited_median'], 0)} | "
              f"{fmt(ps['peak_rss_mb_median'], 1)} | {fmt(ps.get('tree_peak_rss_mb_median'), 1)} | "
              f"{fmt(ps['cpu_s_median'], 2)} |")
    w("")
    w("## Recall by family (pooled over successful runs)")
    w("")
    fams = sorted({d["family"] for d in defects})
    w("| Family | " + " | ".join(TOOL_LABEL[t] for t in tools) + " |")
    w("|---" * (len(tools) + 1) + "|")
    for f in fams:
        cells = []
        for t in tools:
            a = aggregates.get(t, {})
            if a.get("ok_runs", 0) == 0:
                cells.append("not measured")
            else:
                v = a.get("family_recall", {}).get(f)
                cells.append(fmt(v, pct=True) if v is not None else "n/a")
        w(f"| {f} | " + " | ".join(cells) + " |")
    w("")
    w("## Defects each tool missed")
    w("")
    for t in tools:
        a = aggregates.get(t, {})
        w(f"### {TOOL_LABEL[t]}")
        if a.get("ok_runs", 0) == 0:
            w("Not measured: no successful run (see errors below).")
            w("")
            continue
        missed = a.get("missed_in_all_runs", [])
        some = a.get("missed_in_some_runs", [])
        w(f"Missed in every successful run ({len(missed)}): " + (", ".join(f"`{m}`" for m in missed) if missed else "none"))
        w("")
        if some:
            w(f"Missed in some runs only ({len(some)}): " + ", ".join(f"`{m}`" for m in some))
            w("")
    w("## Failures")
    w("")
    any_err = False
    for t in tools:
        for e in aggregates.get(t, {}).get("errors", []):
            any_err = True
            w(f"- {TOOL_LABEL[t]} on `{e['site']}` run {e['run']}: `{str(e['error'])[:600]}`")
    if not any_err:
        w("None.")
    w("")
    w("## Limits of this benchmark")
    w("")
    w("- The fixtures are synthetic and local. Every site is generated from one template, so the pages are more uniform than real sites, and the defects are planted by string edits to that template.")
    w("- The defect catalogue was written from the incumbents' rule id lists (bench/docs/seo/incumbents). Choosing defects that the incumbents define is a bias toward their rule vocabulary, and it can hide defects that no incumbent names.")
    w("- Results are for 127.0.0.1 with a self-signed certificate that the tools trust through NODE_EXTRA_CA_CERTS. They say nothing about behaviour on real networks, real CDNs, rate limits, WAFs, or real sites with real latency.")
    w("- is-agent-ready audits the page it is given plus the origin's discovery paths and never crawls, so it visits one page of every fixture: its clean-page rates cover the clean pages it reported on (the start page), its other clean pages are counted as not visited, its fixture pages/s is undefined, and its precision on the /d/ defect pages is not applicable. The five defects it claims (robots-missing, sitemap-missing, llms-txt-missing, robots-disallow-all, answer-bots-blocked) are the checks its own output proved on their fixtures with a quiet clean-site control (Orca item 782 review); recall_claimed is over those, and recall_all over every planted pair, which it cannot reach. Its per-page detection route is the comparison lane's capability probe, not this bench.")
    w("- Six item-782 classes (the four news-sitemap classes and the two redirect-chain classes) carry no incumbent id: the generic incumbent rules first named for them fired on none of their fixtures, so they count as unclaimed for every incumbent and as detected only by webfold.")
    w("- Tools were run with their documented default settings plus the page limit. Squirrelscan ran with --offline (no cloud checks, no publishing), so its external-link rules were not run (the flag combination is refused by the tool), and its pass runs over plain http: it verifies the served certificate chain itself and refuses a self-signed CA chain regardless of NODE_EXTRA_CA_CERTS, so it cannot fetch the https fixtures. SEOmator ran without --render, so its browser-based rules were not run.")
    w("- Clean pages are minimal stubs: no real analytics, no real legal copy, no real product catalogue. A tool that flags a missing or thin legal or about page is reporting something true about the fixture, and it is counted as a false positive on a clean page.")
    w("- Speed and memory are single-machine numbers for a small number of runs (see the run count). Two memory figures are given: the peak of the largest single process the tool's child tree reaped (wait4 rusage), and the largest sum of resident memory over the tool's whole process tree, sampled from /proc every 100 ms. The sum counts shared pages once per process, so it is an upper bound, and a run shorter than one sample has no tree figure.")
    w("- squirrelscan's JSON caps the page list of each info check at 10 URLs (pagesHasMore). Info findings per page are therefore undercounted for squirrelscan; failing-check page lists are complete.")
    w("- Anything listed under Failures could not be measured. Those tools' numbers are not comparable to the others and are shown as 'not measured'.")
    for t in TOOL_ORDER:
        if t in tools and aggregates.get(t, {}).get("ok_runs", 0) == 0:
            w(f"- {TOOL_LABEL[t]} produced no successful run, so every accuracy number for it is not measured.")
    w("")
    return "\n".join(lines) + "\n"


def main(argv=None) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--tools", default="webfold,seomator,squirrel")
    ap.add_argument("--sites", default="*")
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--max-pages", type=int, default=200)
    ap.add_argument("--out", default=None)
    ap.add_argument("--rescore", default=None, metavar="RESULTS_JSON",
                    help="do not run the tools: re-score the records of an earlier results.json with the current "
                         "scoring code and clean_baseline.json, and write the outputs to --out")
    ap.add_argument("--http", action="store_true",
                    help="serve fixtures over plain http instead of https (a different-origin configuration; "
                         "used for webfold, whose HTTP client does not trust the benchmark certificate)")
    args = ap.parse_args(argv)
    tls = not args.http

    tools_order = ["webfold", "seomator", "squirrel", "isagentready"]
    tools = [t.strip() for t in args.tools.split(",") if t.strip()]
    for t in tools:
        if t not in TOOL_MODULES:
            ap.error(f"unknown tool {t!r}")
    date = datetime.now(timezone.utc).strftime("%Y-%m-%d")
    default_name = date + ("-http" if args.http else "")
    out = Path(args.out) if args.out else BENCH_DIR / "results" / default_name
    out = out.resolve()
    raw_root = out / "raw"
    out.mkdir(parents=True, exist_ok=True)

    catalogue = json.loads((BENCH_DIR / "defects.json").read_text(encoding="utf-8"))
    defects = catalogue["defects"]
    defects_by_id = {d["id"]: d for d in defects}
    truth = json.loads((FIXTURES / "ground_truth.json").read_text(encoding="utf-8"))
    site_names = sorted(s for s in truth["sites"] if fnmatch.fnmatch(s, args.sites))
    if not site_names:
        ap.error(f"no fixture site matches {args.sites!r}")
    coverage = mapping.load_webfold_coverage()
    extra = mapping.load_extra_map()
    site_pages = {s: html_page_count(FIXTURES / s) for s in site_names}

    baseline_all = scoring.load_clean_baseline(BENCH_DIR / "clean_baseline.json")
    meta = environment()
    meta.update({"runs": args.runs, "max_pages": args.max_pages, "sites": site_names, "tools": tools,
                 "origin": "https" if tls else "http"})
    if tls and "squirrel" in tools:
        meta["origin_by_tool"] = {"squirrel": "http"}
    print(f"sites: {len(site_names)}; tools: {tools}; runs: {args.runs}; output: {out}", flush=True)

    records: list[dict] = []
    if args.rescore:
        earlier = json.loads(Path(args.rescore).read_text(encoding="utf-8"))
        records = earlier["records"]
        meta = earlier["meta"]
        tools = sorted({r["tool"] for r in records}, key=lambda t: tools_order.index(t))
        site_names = sorted({r["site"] for r in records})
        print(f"re-scoring {len(records)} records from {args.rescore}", flush=True)
    else:
        # The second origin: a reference library served on its own loopback address, so the clean pages'
        # "further reading" links resolve on the benchmark's own loopback address. squirrelscan refuses
        # self-signed certificate chains regardless of NODE_EXTRA_CA_CERTS, so its pass runs over plain
        # http against its own http reference server (Orca item 898); the report states it under Limits.
        with FixtureServer(FIXTURES / REFERENCE_SITE, port=0, tls=tls, host="127.0.0.2").start() as reference, \
                FixtureServer(FIXTURES / REFERENCE_SITE, port=0, tls=False, host="127.0.0.2").start() as reference_http:
            for tool in tools:
                tool_tls = tls and tool != "squirrel"
                tool_alt = reference_http.base if tool == "squirrel" else reference.base
                for site in site_names:
                    print(f"[{tool} / {site}]", flush=True)
                    records.extend(run_tool_on_site(tool, site, FIXTURES / site, args.runs, args.max_pages, raw_root,
                                                    tls=tool_tls, alt_base=tool_alt))

    aggregates: dict[str, dict] = {}
    scored_by_tool: dict[str, list[dict]] = {}
    for tool in tools:
        tool_records = [r for r in records if r["tool"] == tool]
        scored = []
        for rec in tool_records:
            if not rec["ok"]:
                continue
            site_truth = truth["sites"][rec["site"]]
            cat = record_catalogue(tool, rec)
            scored.append(scoring.score_run(tool, rec["findings"], site_truth, defects_by_id, coverage, extra,
                                            cat, rec["site"], baseline=set(baseline_all.get(tool, {})),
                                            pages_audited=rec.get("pages_audited")))
        scored_by_tool[tool] = scored
        aggregates[tool] = scoring.aggregate_tool(tool, tool_records, scored, defects_by_id, site_pages)

    results = {
        "meta": meta,
        "aggregates": aggregates,
        "truth_summary": {s: {"kind": v["kind"], "planted": v["planted"], "clean_pages": len(v["clean_pages"])}
                          for s, v in truth["sites"].items() if s in site_names},
        "records": records,
    }
    (out / "results.json").write_text(json.dumps(results, indent=2, default=str) + "\n", encoding="utf-8")
    report = build_report(meta, aggregates, tools, truth["sites"], defects, baseline_all)
    (out / "report.md").write_text(report, encoding="utf-8")
    print(f"wrote {out / 'results.json'} and {out / 'report.md'}", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
