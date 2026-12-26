"""Scoring: per-run detection, false positives and precision, then aggregation across runs.

Definitions (see README for the prose version):
  detection      a planted (page, defect) pair is detected when the tool reports a mapped rule on that page
                 (page scope) or anywhere on the site (site scope).
  recall_all     detected pairs / planted pairs, pooled over all successful runs.
  recall_claimed the same, restricted to defects the tool claims (has a rule for).
  clean FP       a clean page is a false positive when it has at least one error or warning finding
                 attributed to it. clean_page_fp_rate = FP clean pages / clean pages, pooled over runs.
                 Findings with no URL are site-level and are reported separately.
  precision      for each defect page: distinct rule keys reported on it (all severities) that are either
                 mapped to the planted defect or also reported on the control page, divided by all
                 distinct rule keys reported on it. Averaged over defect pages that reported something.
  site-defect    a finding that detects the site's own planted site-scope defect and is attributed to
  detections     the root (a clean page) is the detection, not a false positive: it is left out of the
                 clean-page counts (Orca item 782 review; the earlier reports counted it twice).
  partial visit  a run whose tool audited fewer pages than the site has clean pages (a non-crawling
                 tool, or a crawl that stopped at robots.txt) is scored only over the clean pages the
                 tool reported on (any severity); the other clean pages are counted as unvisited
                 (clean_pages_unvisited), and the per-site pages/s is undefined for that run.
"""
from __future__ import annotations

import statistics
import urllib.parse
from collections import defaultdict

import mapping

CONTROL_PATH = "/control.html"
SITE_MARK = "(site)"


def path_of(url: str | None) -> str | None:
    """Normalise a finding URL to a path. /index.html and / are the same page."""
    if not url:
        return None
    path = urllib.parse.urlsplit(url).path or "/"
    # Only a file named exactly index.html is the directory's page: "/d/positive-tabindex.html" is not.
    if path.rsplit("/", 1)[-1] == "index.html":
        path = path[: -len("index.html")] or "/"
    if len(path) > 1 and path.endswith("/"):
        path = path[:-1]
    return path or "/"


def _index_findings(tool: str, findings: list[dict], baseline: set[str] | None = None,
                    ignore_ew: set[str] | None = None):
    """Index findings by page path.

    Returns (keys by path, counts by path, site keys, site counts, error/warning keys by path, folded keys by
    path, folded site keys). A finding may carry `also`: rule codes the tool folded into it because they report
    the same problem. Folded codes count as reported when deciding detection and relevance; they are not
    findings of their own, so they never add to a count or to the precision denominator.

    ignore_ew: rule keys that detect the site's own planted site-scope defect. They stay in the per-page
    key sets (detection reads those) but are not counted as error/warning findings on a page and never
    as a finding outside the baseline, so a detection attributed to the root is not also a clean-page
    false positive.
    """
    by_path: dict[str, set[str]] = defaultdict(set)
    ew_by_path: dict[str, set[str]] = defaultdict(set)
    counts: dict[str, dict[str, int]] = defaultdict(lambda: {"error_warning": 0, "info": 0, "outside": 0})
    site_keys: set[str] = set()
    site_counts = {"error_warning": 0, "info": 0}
    also_by_path: dict[str, set[str]] = defaultdict(set)
    also_of: dict[tuple, set[str]] = defaultdict(set)
    also_site: set[str] = set()
    baseline = baseline or set()
    ignore_ew = ignore_ew or set()
    for f in findings:
        key = mapping.rule_key(tool, f)
        if key is None:
            continue
        path = path_of(f.get("url"))
        level = "info" if f.get("severity") == "info" else "error_warning"
        # only a finding attributed to a page can be a clean-page false positive; a site-level
        # finding (no URL) is counted apart whatever it detects
        if path is not None and level == "error_warning" and key in ignore_ew:
            level = "site_defect"
        folded = {k for k in (mapping.normalize_rule(tool, c) for c in f.get("also") or []) if k}
        if path is None:
            also_site |= folded
        else:
            also_by_path[path] |= folded
            also_of[(path, key)] |= folded
        if path is None:
            site_keys.add(key)
            site_counts[level] += 1
        else:
            if level == "error_warning":
                ew_by_path[path].add(key)
            if level == "error_warning" and key not in baseline:
                counts[path]["outside"] += 1
            by_path[path].add(key)
            if level != "site_defect":
                counts[path][level] += 1
    return by_path, counts, site_keys, site_counts, ew_by_path, also_by_path, also_site, also_of


def score_run(tool: str, findings: list[dict], truth: dict, defects_by_id: dict, coverage: dict,
              extra: dict, catalogue: set[str], site_name: str, baseline: set[str] | None = None,
              pages_audited: int | None = None) -> dict:
    """Score one tool run against one fixture site's ground truth.

    baseline: the rule keys of this tool's clean-page baseline (clean_baseline.json). Clean pages are scored
    twice: with any error or warning, and with an error or warning outside the baseline.
    pages_audited: the page count the tool reported for this run. When it is below the site's clean-page
    count the run is a partial visit: only the clean pages the tool reported on are scored, and the rest
    are counted as unvisited (see the module docstring).
    """
    # The keys that detect this site's own planted site-scope defect: a detection attributed to the
    # root is not also a false positive on a clean page.
    site_defect_keys: set[str] = set()
    for path, did in truth.get("planted", []):
        if path == SITE_MARK:
            site_defect_keys |= mapping.mapped_keys(defects_by_id[did], tool, coverage, extra)
    by_path, counts, site_keys, site_counts, ew_by_path, also_by_path, also_site, also_of = _index_findings(
        tool, findings, baseline, ignore_ew=site_defect_keys)
    all_keys = set(site_keys) | also_site
    for keys in by_path.values():
        all_keys |= keys
    for keys in also_by_path.values():
        all_keys |= keys
    result: dict = {"site": site_name, "detections": [], "clean": [], "site_level": site_counts,
                    "precision": []}

    for path, did in truth.get("planted", []):
        defect = defects_by_id[did]
        mapped = mapping.mapped_keys(defect, tool, coverage, extra)
        if path == SITE_MARK:
            detected = bool(all_keys & mapped)
        else:
            detected = bool((by_path.get(path, set()) | also_by_path.get(path, set())) & mapped)
        result["detections"].append({
            "site": site_name,
            "path": path,
            "defect": did,
            "family": defect["family"],
            "scope": defect["scope"],
            "detected": detected,
            "claimed": mapping.claimed(defect, tool, catalogue, coverage, extra),
            "mapped_keys": sorted(mapped),
        })

    clean_paths = list(truth.get("clean_pages", []))
    clean_total = len(clean_paths)
    partial = pages_audited is not None and pages_audited < clean_total
    if partial:
        # A partial visit: the clean pages the tool reported on (a finding of any severity) are the
        # ones it is known to have visited; the others are unvisited, not clean.
        clean_paths = [p for p in clean_paths if p in by_path]
    for path in clean_paths:
        c = counts.get(path, {"error_warning": 0, "info": 0, "outside": 0})
        result["clean"].append({
            "site": site_name,
            "path": path,
            "fp": c["error_warning"] > 0,
            "error_warning": c["error_warning"],
            "fp_outside": c["outside"] > 0,
            "outside": c["outside"],
            "info": c["info"],
        })
    result["clean_page_count"] = clean_total
    result["clean_pages_scored"] = len(clean_paths)
    result["clean_pages_unvisited"] = clean_total - len(clean_paths)
    result["partial_visit"] = partial
    result["pages_audited"] = pages_audited

    control_keys = by_path.get(CONTROL_PATH, set())
    if truth.get("kind") == "pages":
        for path, did in truth.get("planted", []):
            reported = by_path.get(path, set())
            if not reported:
                result["precision"].append({"site": site_name, "path": path, "defect": did,
                                            "reported": 0, "relevant": 0, "baseline": 0, "precision": None})
                continue
            mapped = mapping.mapped_keys(defects_by_id[did], tool, coverage, extra)
            # A kept finding is relevant when its own code, or a code folded into it, is mapped to the
            # defect or is also reported on the control page.
            accepted = mapped | control_keys | also_by_path.get(CONTROL_PATH, set())
            relevant = {k for k in reported if k in accepted or (also_of.get((path, k), set()) & accepted)}
            baseline = (reported & control_keys) - mapped
            result["precision"].append({
                "site": site_name,
                "path": path,
                "defect": did,
                "reported": len(reported),
                "relevant": len(relevant),
                "baseline": len(baseline),
                "precision": len(relevant) / len(reported),
            })
    result["rules_on_clean_pages"] = sorted({k for p in truth.get("clean_pages", []) for k in by_path.get(p, set())})
    clean_rule_pages: dict[str, int] = defaultdict(int)
    for p in truth.get("clean_pages", []):
        for k in ew_by_path.get(p, set()):
            clean_rule_pages[k] += 1
    result["clean_rule_pages"] = dict(clean_rule_pages)
    result["control_rules"] = sorted(control_keys)
    result["defect_page_rules"] = {p: sorted(by_path.get(p, set())) for p, _ in truth.get("planted", [])
                                   if p != SITE_MARK}
    return result


def _median(values):
    vals = [v for v in values if v is not None]
    return round(statistics.median(vals), 4) if vals else None


def aggregate_tool(tool: str, run_records: list[dict], scored: list[dict], defects_by_id: dict,
                   site_pages: dict[str, int]) -> dict:
    """Aggregate one tool over its runs. scored holds score_run output for each successful run."""
    total = len(run_records)
    ok = [r for r in run_records if r["ok"]]
    out: dict = {
        "runs": total,
        "ok_runs": len(ok),
        "success_rate": round(len(ok) / total, 4) if total else None,
    }
    det_pairs = [d for s in scored for d in s["detections"]]
    if det_pairs:
        out["recall_all"] = round(sum(d["detected"] for d in det_pairs) / len(det_pairs), 4)
        claimed = [d for d in det_pairs if d["claimed"]]
        out["recall_claimed"] = round(sum(d["detected"] for d in claimed) / len(claimed), 4) if claimed else None
        out["claimed_pairs"] = len(claimed)
        out["claimed_pairs_per_run"] = len({(d["site"], d["path"], d["defect"]) for d in claimed})
        out["planted_pairs"] = len(det_pairs) // max(1, len(scored))
        out["defect_entries"] = len({(d["site"], d["path"], d["defect"]) for d in det_pairs})
    else:
        out["recall_all"] = None
        out["recall_claimed"] = None
    # per-family recall, pooled over runs
    fam: dict[str, list[bool]] = defaultdict(list)
    for d in det_pairs:
        fam[d["family"]].append(d["detected"])
    out["family_recall"] = {f: round(sum(v) / len(v), 4) for f, v in sorted(fam.items())}
    out["family_pairs"] = {f: len(v) // max(1, len(scored)) for f, v in sorted(fam.items())}

    # detection by entry across runs: missed in every run, missed in some runs, consistent?
    per_entry: dict[tuple, list[bool]] = defaultdict(list)
    for d in det_pairs:
        per_entry[(d["site"], d["path"], d["defect"])].append(d["detected"])
    missed_all = sorted(f"{k[0]}:{k[2]}" for k, v in per_entry.items() if not any(v))
    missed_some = sorted(f"{k[0]}:{k[2]}" for k, v in per_entry.items() if any(not x for x in v) and any(v))
    out["missed_in_all_runs"] = missed_all
    out["missed_in_some_runs"] = missed_some
    out["inconsistent_entries"] = len(missed_some)
    if det_pairs:
        # the applicable slice: recall_claimed is over the planted pairs the tool claims; the rest are
        # unclaimed and count in recall_all only
        claimed = [d for d in det_pairs if d["claimed"]]
        out["unclaimed_pairs"] = len(det_pairs) - len(claimed)

    # clean pages
    clean = [c for s in scored for c in s["clean"]]
    if clean:
        out["clean_page_fp_rate"] = round(sum(c["fp"] for c in clean) / len(clean), 4)
        pages_site = [c for c in clean if c["site"] == "pages-site"]
        clean_site = [c for c in clean if c["site"] == "clean-site"]
        out["clean_page_fp_rate_pages_site"] = round(sum(c["fp"] for c in pages_site) / len(pages_site), 4) if pages_site else None
        out["clean_page_fp_rate_clean_site"] = round(sum(c["fp"] for c in clean_site) / len(clean_site), 4) if clean_site else None
        out["clean_pages_error_warning_per_page"] = round(sum(c["error_warning"] for c in clean) / len(clean), 3)
        out["clean_page_fp_rate_outside_baseline"] = round(sum(c["fp_outside"] for c in clean) / len(clean), 4)
        out["clean_pages_error_warning_outside_per_page"] = round(sum(c["outside"] for c in clean) / len(clean), 3)
        out["clean_page_fp_rate_outside_baseline_pages_site"] = round(
            sum(c["fp_outside"] for c in pages_site) / len(pages_site), 4) if pages_site else None
        out["clean_page_fp_rate_outside_baseline_clean_site"] = round(
            sum(c["fp_outside"] for c in clean_site) / len(clean_site), 4) if clean_site else None
        out["clean_pages_info_per_page"] = round(sum(c["info"] for c in clean) / len(clean), 3)
    else:
        out["clean_page_fp_rate"] = None
    out["clean_pages_scored"] = sum(s.get("clean_pages_scored", s.get("clean_page_count", 0)) for s in scored)
    out["clean_pages_unvisited"] = sum(s.get("clean_pages_unvisited", 0) for s in scored)
    out["partial_visit_sites"] = sorted({s["site"] for s in scored if s.get("partial_visit")})
    # which rules fire on clean pages, as a share of all clean pages across the successful runs
    rule_pages: dict[str, int] = defaultdict(int)
    clean_total = 0
    for s in scored:
        clean_total += s.get("clean_page_count", 0)
        for k, n in s.get("clean_rule_pages", {}).items():
            rule_pages[k] += n
    out["clean_visits"] = clean_total
    out["clean_rule_frequency"] = [
        {"rule": k, "share_of_clean_pages": round(n / clean_total, 3)}
        for k, n in sorted(rule_pages.items(), key=lambda kv: (-kv[1], kv[0]))
    ] if clean_total else []
    site_level = [s["site_level"] for s in scored]
    if site_level:
        out["site_level_error_warning_per_run"] = round(sum(x["error_warning"] for x in site_level) / len(site_level), 2)
        out["site_level_info_per_run"] = round(sum(x["info"] for x in site_level) / len(site_level), 2)

    # precision on defect pages
    prec = [p for s in scored for p in s["precision"]]
    with_output = [p["precision"] for p in prec if p["precision"] is not None]
    out["precision"] = round(sum(with_output) / len(with_output), 4) if with_output else None
    out["precision_pages"] = len(with_output)
    out["defect_pages_silent"] = sum(1 for p in prec if p["precision"] is None) // max(1, len(scored))
    base = [p["baseline"] / p["reported"] for p in prec if p["reported"]]
    out["baseline_share"] = round(sum(base) / len(base), 4) if base else None

    # speed, requests and resources per site (successful runs only)
    per_site: dict[str, dict] = {}
    sites = sorted({r["site"] for r in run_records})
    for site in sites:
        rs = [r for r in ok if r["site"] == site]
        walls = [r["wall_s"] for r in rs]
        pages = site_pages.get(site)
        med = _median(walls)
        audited = _median([r.get("pages_audited") for r in rs])
        # Pages per second of the fixture is a crawl throughput: defined only when the tool audited
        # every page of the fixture. A tool that audited fewer pages gets the rate over its own pages.
        full_crawl = audited is not None and pages is not None and audited >= pages
        per_site[site] = {
            "runs_ok": len(rs),
            "wall_median_s": med,
            "wall_min_s": round(min(walls), 3) if walls else None,
            "wall_max_s": round(max(walls), 3) if walls else None,
            "pages": pages,
            "pages_per_s": round(pages / med, 3) if (med and pages and full_crawl) else None,
            "pages_per_s_audited": round(audited / med, 3) if (med and audited) else None,
            "full_crawl": full_crawl,
            "requests_median": _median([r.get("requests") for r in rs]),
            "tool_pages_audited_median": audited,
            "peak_rss_mb_median": _median([r.get("peak_rss_mb") for r in rs]),
            "tree_peak_rss_mb_median": _median([r.get("tree_peak_rss_mb") for r in rs]),
            "cpu_s_median": _median([r.get("cpu_s") for r in rs]),
        }
    out["per_site"] = per_site
    all_walls = [r["wall_s"] for r in ok]
    rss = [r["peak_rss_mb"] for r in ok]
    cpu = [r["cpu_s"] for r in ok]
    out["wall_median_s_all_sites"] = _median(all_walls)
    out["peak_rss_mb_median"] = _median(rss)
    out["peak_rss_mb_max"] = round(max(rss), 1) if rss else None
    out["cpu_s_median"] = _median(cpu)
    out["tree_peak_rss_mb_median"] = _median([r.get("tree_peak_rss_mb") for r in ok])
    procs = [r["tree_max_procs"] for r in ok if r.get("tree_max_procs")]
    out["tree_max_procs_max"] = max(procs) if procs else None
    pages_site_pages = site_pages.get("pages-site")
    ps = per_site.get("pages-site", {})
    out["pages_per_s_pages_site"] = ps.get("pages_per_s")
    errors = [{"site": r["site"], "run": r["run"], "error": r["error"]} for r in run_records if not r["ok"]]
    out["errors"] = errors
    return out


BASELINE_CLASSES = ("judgment", "fixture-limit", "home-page", "model")


def load_clean_baseline(path) -> dict[str, dict[str, dict]]:
    """clean_baseline.json: {"tools": {tool: [{"rule", "class", "reason"}, ...]}}. Returns tool -> rule -> entry.

    A baseline entry must name a rule with a class from BASELINE_CLASSES and a reason. Defect-driven rules are
    never baselined: a finding that a planted defect causes stays counted.
    """
    import json
    from pathlib import Path
    doc = json.loads(Path(path).read_text(encoding="utf-8"))
    out: dict[str, dict[str, dict]] = {}
    for tool, entries in doc["tools"].items():
        table: dict[str, dict] = {}
        for entry in entries:
            if entry.get("class") not in BASELINE_CLASSES:
                raise ValueError(f"{tool}:{entry.get('rule')}: class must be one of {BASELINE_CLASSES}")
            if not str(entry.get("reason", "")).strip():
                raise ValueError(f"{tool}:{entry.get('rule')}: every baseline rule needs a reason")
            if entry["rule"] in table:
                raise ValueError(f"{tool}:{entry['rule']} listed twice")
            table[entry["rule"]] = entry
        out[tool] = table
    return out
