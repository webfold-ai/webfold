"""Scoring and report rendering. Pure functions of the results dict (the content of results.json).

Nothing here reads files or the network. `analyze(results)` returns the numbers; `render_report(results)`
turns them into Markdown. Every number in report.md comes from these functions.

Definitions used throughout:
- decided audit: a run's audit with a numeric score (not None) whose scoreDisplayMode is binary,
  numeric or metricSavings. Manual, informative, notApplicable and error audits are not decided.
- fail: a decided audit with score < 0.9 (binary audits are 0 or 1, so this is a score of 0).
- site verdict for an audit: over a tool's successful runs on one site, the median score of the runs in
  which the audit was decided. The verdict is "fail" when that median is below 0.9. An audit with no
  decided run on that site is undecided for that tool.
"""
from __future__ import annotations

import math
import statistics
from collections import Counter, defaultdict

FAIL_BELOW = 0.9
DECIDED_MODES = {"binary", "numeric", "metricSavings"}
CATEGORY_ORDER = ["performance", "accessibility", "best-practices", "seo", "agentic-browsing"]
METRICS = [
    ("first-contentful-paint", "FCP"),
    ("largest-contentful-paint", "LCP"),
    ("total-blocking-time", "TBT"),
    ("cumulative-layout-shift", "CLS"),
    ("speed-index", "Speed Index"),
]
TOOL_LABEL = {"webfold": "webfold", "lighthouse": "Google Lighthouse"}


# ----- primitives --------------------------------------------------------------------------------
def median(values):
    vals = [v for v in values if v is not None]
    return statistics.median(vals) if vals else None


def mean(values):
    vals = [v for v in values if v is not None]
    return sum(vals) / len(vals) if vals else None


def _ranks(values: list[float]) -> list[float]:
    """Average ranks (1-based), ties share the mean of their positions."""
    order = sorted(range(len(values)), key=lambda i: values[i])
    ranks = [0.0] * len(values)
    i = 0
    while i < len(order):
        j = i
        while j + 1 < len(order) and values[order[j + 1]] == values[order[i]]:
            j += 1
        avg = (i + j) / 2 + 1
        for k in range(i, j + 1):
            ranks[order[k]] = avg
        i = j + 1
    return ranks


def pearson(xs: list[float], ys: list[float]):
    """Pearson correlation, or None when n < 3 or either series is constant."""
    if len(xs) != len(ys) or len(xs) < 3:
        return None
    mx, my = sum(xs) / len(xs), sum(ys) / len(ys)
    sxx = sum((x - mx) ** 2 for x in xs)
    syy = sum((y - my) ** 2 for y in ys)
    if sxx == 0 or syy == 0:
        return None
    sxy = sum((x - mx) * (y - my) for x, y in zip(xs, ys))
    return sxy / math.sqrt(sxx * syy)


def spearman(xs: list[float], ys: list[float]):
    """Spearman rank correlation (Pearson on average ranks), or None under the same conditions."""
    if len(xs) != len(ys) or len(xs) < 3:
        return None
    return pearson(_ranks(xs), _ranks(ys))


def _rate(num: int, den: int):
    return round(num / den, 4) if den else None


def _r(v, digits=4):
    return None if v is None else round(v, digits)


# ----- run selection -----------------------------------------------------------------------------
def runs_for(results: dict, tool: str, site: str, ok_only: bool = True) -> list[dict]:
    out = []
    for run in results.get("runs", []):
        if run["tool"] != tool or run["site"] != site:
            continue
        if ok_only and not run.get("ok"):
            continue
        out.append(run)
    return out


def tools_present(results: dict) -> list[str]:
    seen = {r["tool"] for r in results.get("runs", [])}
    return [t for t in ("webfold", "lighthouse") if t in seen]


def sites_present(results: dict) -> list[str]:
    return sorted({r["site"] for r in results.get("runs", [])})


def is_control(results: dict, site: str) -> bool:
    info = results.get("ground_truth", {}).get("sites", {}).get(site, {})
    return info.get("category") is None and info.get("expected_audit") is None and site == "control"


def audit_category(results: dict, audit_id: str):
    """Category of an audit: Lighthouse's grouping first, then webfold's, else 'other'."""
    refs = results.get("audit_refs", {})
    for tool in ("lighthouse", "webfold"):
        for cat, ids in refs.get(tool, {}).items():
            if audit_id in ids:
                return cat
    return "other"


def verdict(runs: list[dict], audit_id: str):
    """Collapse one tool's successful runs on one site into one verdict for one audit."""
    decided = []
    mode = None
    errors = []
    for run in runs:
        rec = run.get("audits", {}).get(audit_id)
        if rec is None:
            continue
        if rec.get("error"):
            errors.append(rec["error"])
        if rec.get("mode") in DECIDED_MODES and rec.get("score") is not None:
            decided.append(rec["score"])
            mode = mode or rec.get("mode")
        else:
            mode = mode or rec.get("mode")
    if not decided:
        return {"decided": False, "score": None, "fail": None, "mode": mode,
                "fail_runs": 0, "runs": len(runs), "error": errors[0] if errors else None}
    med = median(decided)
    fail_runs = sum(1 for s in decided if s < FAIL_BELOW)
    return {"decided": True, "score": med, "fail": med < FAIL_BELOW, "mode": mode,
            "fail_runs": fail_runs, "runs": len(runs), "error": errors[0] if errors else None}


def _site_verdicts(results: dict, tool: str, site: str) -> dict:
    runs = runs_for(results, tool, site)
    ids: set[str] = set()
    for run in runs:
        ids.update(run.get("audits", {}).keys())
    return {aid: verdict(runs, aid) for aid in sorted(ids)}


# ----- sections ----------------------------------------------------------------------------------
def success_section(results: dict, tools: list[str]) -> dict:
    out = {}
    for tool in tools:
        runs = [r for r in results["runs"] if r["tool"] == tool]
        ok = [r for r in runs if r.get("ok")]
        failures = [{"site": r["site"], "run": r["run"], "error": (r.get("error") or "")[:300],
                     "timed_out": bool(r.get("timed_out"))} for r in runs if not r.get("ok")]
        out[tool] = {"runs": len(runs), "ok": len(ok), "rate": _rate(len(ok), len(runs)), "failures": failures}
    return out


def detection_section(results: dict, tools: list[str]) -> dict:
    truth = results.get("ground_truth", {}).get("sites", {})
    planted = [s for s in sites_present(results) if truth.get(s, {}).get("expected_audit")]
    not_scorable = [s for s in sites_present(results)
                    if s in truth and not truth[s].get("expected_audit") and not is_control(results, s)]
    per_tool: dict = {}
    for tool in tools:
        rows = []
        for site in planted:
            info = truth[site]
            aid = info["expected_audit"]
            runs = runs_for(results, tool, site)
            v = verdict(runs, aid) if runs else None
            if v is None:
                status, detected = "no successful run", False
            elif not v["decided"]:
                status, detected = f"not scored ({v['mode'] or 'absent'})", False
            else:
                status, detected = ("detected" if v["fail"] else "missed"), bool(v["fail"])
            raw = [r["audits"][aid]["score"] for r in runs
                   if aid in r.get("audits", {}) and r["audits"][aid].get("score") is not None]
            raw_median = median(raw)
            rows.append({"site": site, "category": info["category"], "expected_audit": aid,
                         "status": status, "detected": detected,
                         "score": _r(v["score"]) if v else None,
                         "fail_runs": v["fail_runs"] if v else 0,
                         "runs": v["runs"] if v else 0,
                         "mode": (v or {}).get("mode"),
                         # Supplementary: the median score whatever the display mode (informative included).
                         "raw_score": _r(raw_median),
                         "detected_any_mode": bool(detected or (raw_median is not None and raw_median < FAIL_BELOW))})
        det = sum(1 for r in rows if r["detected"])
        by_cat = {}
        for cat in sorted({r["category"] for r in rows}):
            sub = [r for r in rows if r["category"] == cat]
            by_cat[cat] = {"planted": len(sub), "detected": sum(1 for r in sub if r["detected"]),
                           "recall": _rate(sum(1 for r in sub if r["detected"]), len(sub))}
        controls = [s for s in sites_present(results) if is_control(results, s)]
        false_alarms = []
        for site in controls:
            for aid, v in _site_verdicts(results, tool, site).items():
                if v["decided"] and v["fail"]:
                    false_alarms.append({"site": site, "audit": aid, "category": audit_category(results, aid),
                                         "score": _r(v["score"]), "fail_runs": v["fail_runs"], "runs": v["runs"]})
        false_alarms.sort(key=lambda d: (d["category"], d["audit"]))
        det_any = sum(1 for r in rows if r["detected_any_mode"])
        per_tool[tool] = {"planted": len(rows), "detected": det, "recall": _rate(det, len(rows)),
                          "detected_any_mode": det_any, "recall_any_mode": _rate(det_any, len(rows)),
                          "by_category": by_cat, "rows": rows, "control_false_alarms": false_alarms,
                          "control_sites": controls}
    return {"planted_sites": planted, "unscored_sites": not_scorable, "per_tool": per_tool}


def agreement_section(results: dict, tools: list[str]) -> dict:
    if len(tools) < 2:
        return {"available": False}
    a, b = tools
    truth = results.get("ground_truth", {}).get("sites", {})
    overall = {"pairs": 0, "agree": 0}
    per_cat: dict = defaultdict(lambda: {"pairs": 0, "agree": 0})
    disagree_by_audit: Counter = Counter()
    direction: dict = defaultdict(lambda: Counter())
    unscored_where_other: dict = {a: Counter(), b: Counter()}
    unscored_examples: dict = {a: {}, b: {}}
    for site in sites_present(results):
        va = _site_verdicts(results, a, site)
        vb = _site_verdicts(results, b, site)
        for aid in sorted(set(va) | set(vb)):
            x = va.get(aid)
            y = vb.get(aid)
            xd = bool(x and x["decided"])
            yd = bool(y and y["decided"])
            if xd and yd:
                cat = audit_category(results, aid)
                overall["pairs"] += 1
                per_cat[cat]["pairs"] += 1
                if x["fail"] == y["fail"]:
                    overall["agree"] += 1
                    per_cat[cat]["agree"] += 1
                else:
                    disagree_by_audit[aid] += 1
                    failing = TOOL_LABEL[a] if x["fail"] else TOOL_LABEL[b]
                    direction[aid][f"{failing} fails"] += 1
            # Decided by one tool, not by the other (error, notApplicable, manual, informative, absent).
            for tool, mine, other, other_dec, mine_dec in ((a, x, y, yd, xd), (b, y, x, xd, yd)):
                if not mine_dec and other_dec:
                    mode = (mine or {}).get("mode") or "absent"
                    unscored_where_other[tool][f"{aid} ({mode})"] += 1
                    if mine and mine.get("error"):
                        unscored_examples[tool].setdefault(aid, mine["error"])
    cats = {}
    for cat in sorted(per_cat, key=lambda c: (CATEGORY_ORDER.index(c) if c in CATEGORY_ORDER else 99, c)):
        p = per_cat[cat]
        cats[cat] = {"pairs": p["pairs"], "agree": p["agree"], "share": _rate(p["agree"], p["pairs"])}
    top = []
    for aid, n in disagree_by_audit.most_common(12):
        top.append({"audit": aid, "category": audit_category(results, aid), "disagreements": n,
                    "direction": dict(direction[aid].most_common())})
    unscored = {}
    for tool in tools:
        other = b if tool == a else a
        unscored[tool] = {
            "unscored_where_other_scored": sum(unscored_where_other[tool].values()),
            "top": unscored_where_other[tool].most_common(15),
        }
    return {"available": True, "tools": [a, b],
            "pairs": overall["pairs"], "agree": overall["agree"],
            "share": _rate(overall["agree"], overall["pairs"]), "by_category": cats,
            "top_disagreements": top, "unscored": unscored,
            "webfold_error_messages": _error_messages(results, "webfold")}


def _error_messages(results: dict, tool: str) -> list[dict]:
    """Distinct error messages a tool gave for audits in its successful runs, with counts."""
    counts: Counter = Counter()
    audits_for: dict = defaultdict(set)
    for run in results.get("runs", []):
        if run["tool"] != tool or not run.get("ok"):
            continue
        for aid, rec in run.get("audits", {}).items():
            if rec.get("mode") == "error" or rec.get("error"):
                msg = rec.get("error") or "(error mode, no message)"
                counts[msg] += 1
                audits_for[msg].add(aid)
    return [{"message": m, "count": n, "audits": sorted(audits_for[m])} for m, n in counts.most_common()]


def category_section(results: dict, tools: list[str]) -> dict:
    if len(tools) < 2:
        return {"available": False}
    a, b = tools
    cats = []
    for cat in CATEGORY_ORDER:
        if any(cat in r.get("categories", {}) for r in results["runs"]):
            cats.append(cat)
    rows = []
    per_cat = {}
    for site in sites_present(results):
        for cat in cats:
            vals = {}
            for tool in (a, b):
                sc = [r["categories"].get(cat) for r in runs_for(results, tool, site)]
                sc = [s for s in sc if s is not None]
                vals[tool] = None if not sc else round(statistics.median(sc) * 100, 2)
            rows.append({"site": site, "category": cat, "webfold": vals[a], "lighthouse": vals[b]})
    for cat in cats:
        pairs = [(r["webfold"], r["lighthouse"]) for r in rows if r["category"] == cat]
        both = [(w, l) for w, l in pairs if w is not None and l is not None]
        missing = sum(1 for w, _ in pairs if w is None)
        xs = [w for w, _ in both]
        ys = [l for _, l in both]
        per_cat[cat] = {
            "sites_compared": len(both), "webfold_missing": missing,
            "mean_abs_diff": _r(mean([abs(w - l) for w, l in both]), 2),
            "mean_webfold": _r(mean(xs), 2), "mean_lighthouse": _r(mean(ys), 2),
            "pearson": _r(pearson(xs, ys)), "spearman": _r(spearman(xs, ys)),
        }
    return {"available": True, "tools": [a, b], "categories": cats, "per_category": per_cat, "rows": rows}


def metrics_section(results: dict, tools: list[str]) -> dict:
    if len(tools) < 2:
        return {"available": False}
    a, b = tools
    out = {}
    for aid, label in METRICS:
        pairs = []
        modelled_runs = 0
        total_runs = 0
        for site in sites_present(results):
            vals = {}
            for tool in (a, b):
                runs = runs_for(results, tool, site)
                v = [r["audits"][aid]["value"] for r in runs
                     if aid in r.get("audits", {}) and r["audits"][aid].get("value") is not None]
                vals[tool] = median(v)
                if tool == a:
                    for r in runs:
                        if aid in r.get("audits", {}):
                            total_runs += 1
                            if r["audits"][aid].get("modelled"):
                                modelled_runs += 1
            if vals[a] is not None and vals[b] is not None:
                pairs.append({"site": site, "webfold": vals[a], "lighthouse": vals[b]})
        xs = [p["webfold"] for p in pairs]
        ys = [p["lighthouse"] for p in pairs]
        abs_d = [abs(x - y) for x, y in zip(xs, ys)]
        rel = [abs(x - y) / y for x, y in zip(xs, ys) if y > 0]
        out[aid] = {
            "label": label, "unit": "ms" if aid != "cumulative-layout-shift" else "unitless",
            "pairs": pairs, "sites_compared": len(pairs),
            "median_abs_diff": _r(median(abs_d), 3),
            "median_rel_diff": _r(median(rel), 4), "rel_pairs": len(rel),
            "spearman": _r(spearman(xs, ys)),
            "webfold_modelled_runs": modelled_runs, "webfold_audit_runs": total_runs,
        }
    diag = {}
    for tool in (a, b):
        ok = [r for r in results["runs"] if r["tool"] == tool and r.get("ok")]
        si_fcp = [r for r in ok if r["audits"].get("speed-index", {}).get("value") is not None
                  and r["audits"].get("first-contentful-paint", {}).get("value") is not None]
        same = sum(1 for r in si_fcp if abs(r["audits"]["speed-index"]["value"]
                                             - r["audits"]["first-contentful-paint"]["value"]) < 1e-6)
        distinct = {}
        for aid, _ in METRICS:
            vals = set()
            for site in sites_present(results):
                v = [r["audits"][aid]["value"] for r in runs_for(results, tool, site)
                     if aid in r.get("audits", {}) and r["audits"][aid].get("value") is not None]
                if v:
                    vals.add(round(median(v), 3))
            distinct[aid] = len(vals)
        diag[tool] = {"speed_index_equals_fcp_runs": same, "runs_with_both": len(si_fcp),
                      "distinct_site_medians": distinct}
    return {"available": True, "tools": [a, b], "metrics": out, "diagnostics": diag}


def speed_section(results: dict, tools: list[str]) -> dict:
    out = {}
    for tool in tools:
        ok = [r for r in results["runs"] if r["tool"] == tool and r.get("ok")]
        walls = [r["wall_s"] for r in ok if r.get("wall_s") is not None]
        med_wall = median(walls)
        out[tool] = {
            "runs_ok": len(ok),
            "median_wall_s": _r(med_wall, 3),
            "min_wall_s": _r(min(walls), 3) if walls else None,
            "max_wall_s": _r(max(walls), 3) if walls else None,
            "median_cpu_s": _r(median([r.get("cpu_s") for r in ok]), 3),
            "median_peak_rss_mb_wait4": _r(median([r.get("peak_rss_mb") for r in ok]), 1),
            "median_tree_peak_rss_mb": _r(median([r.get("tree_peak_rss_mb") for r in ok]), 1),
            "median_tree_cpu_s": _r(median([r.get("tree_cpu_s") for r in ok]), 3),
            "median_tree_max_procs": _r(median([r.get("tree_max_procs") for r in ok]), 1),
            "pages_per_minute": _r(60.0 / med_wall, 2) if med_wall else None,
        }
    return out


# ----- measurements added with the heavier fixtures ----------------------------------------------
# Three measurements, each a pure function of results.json:
#   decided_coverage_section: over (site, audit) pairs where Lighthouse returned a score or notApplicable,
#       the share where webfold also did. Lighthouse is the reference, so webfold's errors and absences count.
#   outcome_split_section: over pairs both tools decided, the 2x2 of pass/fail, and agreement on the pairs
#       where at least one tool fails.
#   metric_quality_section, expected_heavy_section, stability_section: metric agreement per fixture group,
#       expected audits on the heavier fixtures, and run-to-run stability.
COVERED_STATUS = {"scored", "not-applicable"}
QUALITY_METRICS = [
    ("first-contentful-paint", "FCP"),
    ("largest-contentful-paint", "LCP"),
    ("total-blocking-time", "TBT"),
    ("speed-index", "Speed Index"),
    ("cumulative-layout-shift", "CLS"),
    ("interactive", "TTI"),
]
TOOLS_PAIR = ("webfold", "lighthouse")


def tool_status(runs: list[dict], audit_id: str) -> str:
    """One status for one tool on one site, from its successful runs.

    scored: a decided score (binary, numeric or metricSavings) in at least one run.
    otherwise the most common scoreDisplayMode of the audit's records (ties: first seen), e.g.
    not-applicable, error, manual, informative. absent: the audit is in no run. no-run: no successful run.
    """
    if not runs:
        return "no-run"
    modes: list[str] = []
    for run in runs:
        rec = run.get("audits", {}).get(audit_id)
        if rec is None:
            continue
        if rec.get("mode") in DECIDED_MODES and rec.get("score") is not None:
            return "scored"
        modes.append(rec.get("mode") or "none")
    if not modes:
        return "absent"
    mode = Counter(modes).most_common(1)[0][0]
    return "not-applicable" if mode == "notApplicable" else mode


def _common_error(runs: list[dict], audit_id: str):
    msgs = [run["audits"][audit_id].get("error") for run in runs
            if audit_id in run.get("audits", {}) and run["audits"][audit_id].get("error")]
    return Counter(msgs).most_common(1)[0][0] if msgs else None


def decided_coverage_section(results: dict, tools: list[str]) -> dict:
    if set(TOOLS_PAIR) - set(tools):
        return {"available": False}
    wf, lh = TOOLS_PAIR
    rows = []
    for site in sites_present(results):
        lh_runs = runs_for(results, lh, site)
        wf_runs = runs_for(results, wf, site)
        ids: set[str] = set()
        for run in lh_runs + wf_runs:
            ids.update(run.get("audits", {}).keys())
        for aid in sorted(ids):
            ls = tool_status(lh_runs, aid)
            if ls not in COVERED_STATUS:
                continue
            ws = tool_status(wf_runs, aid)
            rows.append({"site": site, "audit": aid, "category": audit_category(results, aid),
                         "lighthouse": ls, "webfold": ws, "covered": ws in COVERED_STATUS,
                         "webfold_error": _common_error(wf_runs, aid)})
    total = len(rows)
    covered = sum(1 for r in rows if r["covered"])
    cats = {}
    for cat in sorted({r["category"] for r in rows},
                      key=lambda c: (CATEGORY_ORDER.index(c) if c in CATEGORY_ORDER else 99, c)):
        sub = [r for r in rows if r["category"] == cat]
        cats[cat] = {"pairs": len(sub), "covered": sum(1 for r in sub if r["covered"]),
                     "share": _rate(sum(1 for r in sub if r["covered"]), len(sub))}
    per_audit = []
    by_audit: dict = defaultdict(list)
    for r in rows:
        by_audit[r["audit"]].append(r)
    for aid, sub in by_audit.items():
        n_cov = sum(1 for r in sub if r["covered"])
        if n_cov == len(sub):
            continue
        reasons = Counter(r["webfold"] for r in sub if not r["covered"])
        msgs = Counter(r["webfold_error"] for r in sub if not r["covered"] and r["webfold_error"])
        per_audit.append({"audit": aid, "category": sub[0]["category"], "pairs": len(sub), "covered": n_cov,
                          "share": _rate(n_cov, len(sub)), "webfold_not_covered": dict(reasons.most_common()),
                          "webfold_error": msgs.most_common(1)[0][0] if msgs else None})
    per_audit.sort(key=lambda d: (d["share"], d["audit"]))
    return {"available": True, "pairs": total, "covered": covered, "share": _rate(covered, total),
            "by_category": cats, "below_full": per_audit, "audits_in_universe": len(by_audit),
            "rule": ("universe: (site, audit) with Lighthouse status scored or not-applicable; covered: webfold "
                     "status scored or not-applicable")}


def decided_rows(results: dict) -> list[dict]:
    """Pairs both tools decided: one row each with webfold's and Lighthouse's fail verdicts."""
    wf, lh = TOOLS_PAIR
    rows = []
    for site in sites_present(results):
        vw = _site_verdicts(results, wf, site)
        vl = _site_verdicts(results, lh, site)
        for aid in sorted(set(vw) | set(vl)):
            x, y = vw.get(aid), vl.get(aid)
            if x and x["decided"] and y and y["decided"]:
                rows.append({"site": site, "audit": aid, "category": audit_category(results, aid),
                             "webfold_fail": bool(x["fail"]), "lighthouse_fail": bool(y["fail"])})
    return rows


def outcome_split(rows: list[dict]) -> dict:
    both_pass = sum(1 for r in rows if not r["webfold_fail"] and not r["lighthouse_fail"])
    both_fail = sum(1 for r in rows if r["webfold_fail"] and r["lighthouse_fail"])
    wf_only = sum(1 for r in rows if r["webfold_fail"] and not r["lighthouse_fail"])
    lh_only = sum(1 for r in rows if r["lighthouse_fail"] and not r["webfold_fail"])
    any_fail = both_fail + wf_only + lh_only
    return {"pairs": len(rows), "both_pass": both_pass, "both_fail": both_fail,
            "webfold_only_fail": wf_only, "lighthouse_only_fail": lh_only,
            "any_fail_pairs": any_fail, "agreement_any_fail": _rate(both_fail, any_fail),
            "agreement_all": _rate(both_pass + both_fail, len(rows))}


def outcome_split_section(results: dict, tools: list[str]) -> dict:
    if set(TOOLS_PAIR) - set(tools):
        return {"available": False}
    rows = decided_rows(results)
    overall = outcome_split(rows)
    cats = sorted({r["category"] for r in rows},
                  key=lambda c: (CATEGORY_ORDER.index(c) if c in CATEGORY_ORDER else 99, c))
    per_cat = {c: outcome_split([r for r in rows if r["category"] == c]) for c in cats}
    per_audit: dict = {}
    for r in rows:
        if r["webfold_fail"] != r["lighthouse_fail"]:
            d = per_audit.setdefault(r["audit"], {"audit": r["audit"], "category": r["category"],
                                                  "webfold_only_fail": 0, "lighthouse_only_fail": 0})
            d["webfold_only_fail" if r["webfold_fail"] else "lighthouse_only_fail"] += 1
    return {"available": True, "overall": overall, "by_category": per_cat,
            "one_sided_by_audit": sorted(per_audit.values(), key=lambda d: (-(d["webfold_only_fail"]
                                                                            + d["lighthouse_only_fail"]),
                                                                          d["audit"]))}


def _group_sites(results: dict, group: str) -> list[str]:
    truth = results.get("ground_truth", {}).get("sites", {})
    return [s for s in sites_present(results) if truth.get(s, {}).get("group") == group]


def _site_metric(results: dict, tool: str, site: str, aid: str):
    vals = [r["audits"][aid]["value"] for r in runs_for(results, tool, site)
            if aid in r.get("audits", {}) and r["audits"][aid].get("value") is not None]
    return median(vals)


def metric_quality_section(results: dict, tools: list[str], group: str = "heavy") -> dict:
    if set(TOOLS_PAIR) - set(tools):
        return {"available": False}
    wf, lh = TOOLS_PAIR
    sites = _group_sites(results, group)
    out = {}
    for aid, label in QUALITY_METRICS:
        rows = []
        for site in sites:
            w = _site_metric(results, wf, site, aid)
            l = _site_metric(results, lh, site, aid)
            row = {"site": site, "webfold": _r(w, 3), "lighthouse": _r(l, 3), "abs_diff": None, "rel_diff": None}
            if w is not None and l is not None:
                row["abs_diff"] = _r(abs(w - l), 3)
                row["rel_diff"] = _r(abs(w - l) / l, 4) if l > 0 else None
            rows.append(row)
        both = [r for r in rows if r["webfold"] is not None and r["lighthouse"] is not None]
        xs = [r["webfold"] for r in both]
        ys = [r["lighthouse"] for r in both]
        # Medians over unrounded differences (the rows hold rounded values for display only).
        rel = [abs(w - l) / l for w, l in zip(xs, ys) if l > 0]
        all_w = {round(_site_metric(results, wf, s, aid), 3) for s in sites_present(results)
                 if _site_metric(results, wf, s, aid) is not None}
        grp_w = {round(r["webfold"], 3) for r in rows if r["webfold"] is not None}
        out[aid] = {"label": label, "rows": rows, "sites_compared": len(both),
                    "webfold_missing": sum(1 for r in rows if r["webfold"] is None),
                    "lighthouse_missing": sum(1 for r in rows if r["lighthouse"] is None),
                    "median_abs_diff": _r(median([r["abs_diff"] for r in both]), 3),
                    "median_rel_diff": _r(median(rel), 4), "rel_pairs": len(rel),
                    "spearman": _r(spearman(xs, ys)),
                    "distinct_webfold_group": len(grp_w), "distinct_webfold_all": len(all_w),
                    "sites_all": len(sites_present(results))}
    return {"available": True, "group": group, "sites": sites, "metrics": out}


def _cv(values: list[float]):
    """Sample coefficient of variation, or None when fewer than two values or the mean is 0."""
    if len(values) < 2:
        return None
    m = sum(values) / len(values)
    if m == 0:
        return None
    return statistics.stdev(values) / abs(m)


def stability_section(results: dict, tools: list[str]) -> dict:
    out = {}
    for tool in tools:
        sites = sites_present(results)
        per_audit: dict = defaultdict(lambda: {"sites_checked": 0, "sites_unstable": 0})
        for site in sites:
            runs = runs_for(results, tool, site)
            ids: set[str] = set()
            for run in runs:
                ids.update(run.get("audits", {}).keys())
            for aid in ids:
                outcomes = []
                for run in runs:
                    rec = run.get("audits", {}).get(aid)
                    if rec and rec.get("mode") in DECIDED_MODES and rec.get("score") is not None:
                        outcomes.append(rec["score"] < FAIL_BELOW)
                if len(outcomes) < 2:
                    continue
                per_audit[aid]["sites_checked"] += 1
                if len(set(outcomes)) > 1:
                    per_audit[aid]["sites_unstable"] += 1
        unstable = [{"audit": a, "category": audit_category(results, a), **v}
                    for a, v in sorted(per_audit.items()) if v["sites_unstable"]]
        checked_total = sum(v["sites_checked"] for v in per_audit.values())
        unstable_total = sum(v["sites_unstable"] for v in per_audit.values())
        cv = {}
        for aid, label in QUALITY_METRICS:
            cvs = []
            zero_mean = 0
            for site in sites:
                vals = [r["audits"][aid]["value"] for r in runs_for(results, tool, site)
                        if aid in r.get("audits", {}) and r["audits"][aid].get("value") is not None]
                if len(vals) < 2:
                    continue
                c = _cv(vals)
                if c is None:
                    zero_mean += 1
                else:
                    cvs.append(c)
            cv[aid] = {"label": label, "median_cv": _r(median(cvs), 4), "sites_used": len(cvs),
                       "sites_excluded_mean_zero": zero_mean}
        out[tool] = {"audits_checked_pairs": checked_total, "audit_outcomes_unstable": unstable_total,
                     "unstable_audits": unstable, "metric_cv": cv}
    return {"available": True, "tools": [t for t in tools], "per_tool": out}


def expected_heavy_section(results: dict, tools: list[str]) -> dict:
    """For every site in a non-basic group: each expected audit's status per tool, and for negative sites
    the audits that fail. Recall above uses only the primary expected audit; this lists all of them."""
    truth = results.get("ground_truth", {}).get("sites", {})
    rows = []
    negatives = []
    for site in sites_present(results):
        info = truth.get(site, {})
        if info.get("group", "basic") == "basic":
            continue
        for aid in info.get("expected_audits", []):
            cells = {}
            for tool in tools:
                runs = runs_for(results, tool, site)
                v = verdict(runs, aid) if runs else None
                if v is None:
                    cells[tool] = "no run"
                elif not v["decided"]:
                    cells[tool] = f"not scored ({v['mode'] or 'absent'})"
                else:
                    cells[tool] = f"{'fail' if v['fail'] else 'pass'} ({_r(v['score'], 2)})"
            rows.append({"site": site, "audit": aid, "primary": aid == info.get("expected_audit"),
                         "cells": cells})
        if info.get("negative"):
            entry = {"site": site, "failing": {}}
            for tool in tools:
                fails = []
                for aid, v in _site_verdicts(results, tool, site).items():
                    if v["decided"] and v["fail"]:
                        fails.append({"audit": aid, "category": audit_category(results, aid),
                                      "score": _r(v["score"], 2)})
                entry["failing"][tool] = fails
            negatives.append(entry)
    counts = {}
    for tool in tools:
        det = sum(1 for r in rows if r["cells"].get(tool, "").startswith("fail"))
        counts[tool] = {"expected_pairs": len(rows), "failing": det}
    return {"available": True, "rows": rows, "negatives": negatives, "counts": counts}


def analyze(results: dict) -> dict:
    tools = tools_present(results)
    return {
        "tools": tools,
        "success": success_section(results, tools),
        "detection": detection_section(results, tools),
        "agreement": agreement_section(results, tools),
        "categories": category_section(results, tools),
        "metrics": metrics_section(results, tools),
        "speed": speed_section(results, tools),
        "coverage": decided_coverage_section(results, tools),
        "outcome_split": outcome_split_section(results, tools),
        "metric_quality": metric_quality_section(results, tools),
        "expected_heavy": expected_heavy_section(results, tools),
        "stability": stability_section(results, tools),
    }


# ----- report ------------------------------------------------------------------------------------
def _pct(v):
    return "n/a" if v is None else f"{v * 100:.1f}%"


def _num(v, digits=2):
    if v is None:
        return "n/a"
    if isinstance(v, float):
        return f"{v:.{digits}f}"
    return str(v)


def _pct_or_na(v):
    return "n/a" if v is None else f"{v * 100:.1f}%"


def _render_wide(L: list[str], w, an: dict, results: dict) -> None:
    tools = an["tools"]
    truth = results.get("ground_truth", {}).get("sites", {})
    groups = Counter(info.get("group", "basic") for s, info in truth.items() if s in sites_present(results))
    w("## 7. Decided coverage")
    w("")
    cov = an["coverage"]
    if not cov.get("available"):
        w("Not available: both tools are needed.")
    else:
        w(f"Rule: {cov['rule']}. Lighthouse's status for a pair is taken over its successful runs: scored if "
          "any run decided it, otherwise the most common scoreDisplayMode. webfold's status is taken the same way. "
          "Pairs where webfold is error, manual, informative or absent (or had no successful run) are not covered.")
        w("")
        w(f"Overall: webfold decided {cov['covered']} of {cov['pairs']} pairs that Lighthouse decided or marked "
          f"not-applicable ({_pct_or_na(cov['share'])}). Audits in that universe: {cov['audits_in_universe']}.")
        w("")
        w("| Category | Pairs | Covered by webfold | Share |")
        w("|---|---|---|---|")
        for c, v in cov["by_category"].items():
            w(f"| {c} | {v['pairs']} | {v['covered']} | {_pct_or_na(v['share'])} |")
        w("")
        below = cov["below_full"]
        w(f"Audits below 100% ({len(below)}), lowest share first. `not covered` counts webfold's status on the "
          "pairs it did not cover; the error is webfold's most common message for that audit.")
        w("")
        if below:
            w("| Audit | Category | Pairs | Covered | Share | webfold not covered as | webfold error |")
            w("|---|---|---|---|---|---|---|")
            for d in below:
                kinds = ", ".join(f"{k} x{n}" for k, n in d["webfold_not_covered"].items())
                msg = (d["webfold_error"] or "(no message)").replace("|", "/")[:200]
                w(f"| {d['audit']} | {d['category']} | {d['pairs']} | {d['covered']} | {_pct_or_na(d['share'])} | "
                  f"{kinds} | {msg} |")
        else:
            w("None: webfold covers every pair.")
    w("")

    w("## 8. Agreement by outcome")
    w("")
    osp = an["outcome_split"]
    if not osp.get("available"):
        w("Not available: both tools are needed.")
    else:
        w("Pairs both tools decided, split by outcome (webfold first in each name). Agreement on the pairs where "
          "at least one tool fails is both-fail over all pairs with at least one fail, so pass/pass pairs do not "
          "count.")
        w("")
        o = osp["overall"]

        def split_row(label, v):
            return (f"| {label} | {v['pairs']} | {v['both_pass']} | {v['both_fail']} | {v['webfold_only_fail']} | "
                    f"{v['lighthouse_only_fail']} | {v['any_fail_pairs']} | {_pct_or_na(v['agreement_any_fail'])} | "
                    f"{_pct_or_na(v['agreement_all'])} |")
        w("| Scope | Pairs | Both pass | Both fail | webfold-only fail | Lighthouse-only fail | At least one fails "
          "| Agreement, at least one fails | Agreement, all pairs |")
        w("|---|---|---|---|---|---|---|---|---|")
        w(split_row("all", o))
        for c, v in osp["by_category"].items():
            w(split_row(c, v))
        w("")
        w("Audits where exactly one tool fails, most often first:")
        w("")
        if osp["one_sided_by_audit"]:
            w("| Audit | Category | webfold-only fail | Lighthouse-only fail |")
            w("|---|---|---|---|")
            for d in osp["one_sided_by_audit"]:
                w(f"| {d['audit']} | {d['category']} | {d['webfold_only_fail']} | {d['lighthouse_only_fail']} |")
        else:
            w("None.")
    w("")

    w("## 9. Metric quality on the heavier fixtures")
    w("")
    mq = an["metric_quality"]
    if not mq.get("available"):
        w("Not available: both tools are needed.")
    else:
        w(f"Sites in group `{mq['group']}`: {len(mq['sites'])} ({', '.join(mq['sites'])}). Each value is the median "
          "over a tool's successful runs. Absolute difference is |webfold - Lighthouse|; relative difference is that "
          "over Lighthouse (Lighthouse above 0 only). Medians and Spearman are across these sites. Distinct webfold "
          "values counts the distinct per-site medians (3 decimals): 1 means the model returns one value everywhere.")
        w("")
        w("| Metric | Sites | Median abs diff | Median rel diff | Spearman | Distinct webfold values (group) | "
          "Distinct webfold values (all sites) |")
        w("|---|---|---|---|---|---|---|")
        for aid, m in mq["metrics"].items():
            w(f"| {m['label']} | {m['sites_compared']} | {_num(m['median_abs_diff'], 3)} | "
              f"{_num(m['median_rel_diff'], 3)} | {_num(m['spearman'])} | {m['distinct_webfold_group']} | "
              f"{m['distinct_webfold_all']} of {m['sites_all']} |")
        w("")
        w("Per site (webfold / Lighthouse, the metric's own unit; TTI is `interactive`, CLS is unitless):")
        w("")
        head = "| Site | " + " | ".join(m["label"] for m in mq["metrics"].values()) + " |"
        w(head)
        w("|---|" + "---|" * len(mq["metrics"]))
        for site in mq["sites"]:
            cells = []
            for m in mq["metrics"].values():
                r = next(x for x in m["rows"] if x["site"] == site)
                cells.append(f"{_num(r['webfold'], 2)} / {_num(r['lighthouse'], 2)}")
            w(f"| {site} | " + " | ".join(cells) + " |")
        w("")
        missing = {aid: m["webfold_missing"] for aid, m in mq["metrics"].items() if m["webfold_missing"]}
        if missing:
            w("webfold has no value for: " + ", ".join(f"{mq['metrics'][a]['label']} on {n} site(s)"
                                                      for a, n in missing.items()) + ".")
            w("")
    w("")

    w("## 10. Expected audits on the heavier fixtures")
    w("")
    eh = an["expected_heavy"]
    w("Every audit each heavier planted site should fail (`expected_audits` in ground_truth.json); the first one is "
      "the primary expected audit used for recall in section 2. Cells: fail or pass with the median score, or why "
      "the audit was not scored. Negative sites are listed below the table with the audits each tool failed.")
    w("")
    w("| Site | Audit | Primary | " + " | ".join(TOOL_LABEL[t] for t in tools) + " |")
    w("|---|---|---|" + "---|" * len(tools))
    for r in eh["rows"]:
        w(f"| {r['site']} | {r['audit']} | {'yes' if r['primary'] else ''} | "
          + " | ".join(r["cells"].get(t, "n/a") for t in tools) + " |")
    w("")
    w("Expected audits that fail, per tool: " + "; ".join(
        f"{TOOL_LABEL[t]} {eh['counts'][t]['failing']} of {eh['counts'][t]['expected_pairs']}" for t in tools) + ".")
    w("")
    if eh["negatives"]:
        w("Negative sites (should not fail the audit their condition touches). Audits each tool failed there:")
        w("")
        for n in eh["negatives"]:
            parts = []
            for t in tools:
                names = [f"{f['audit']} ({f['score']})" for f in n["failing"][t]]
                parts.append(f"{TOOL_LABEL[t]}: " + (", ".join(names) if names else "none"))
            w(f"- {n['site']}: " + "; ".join(parts))
        w("")

    w("## 11. Run-to-run stability")
    w("")
    st = an["stability"]
    if not st.get("available"):
        w("Not available.")
    else:
        w("An audit is unstable on a site when its pass/fail outcome differs between the decided runs of that tool "
          "(the site needs at least two decided runs). Coefficient of variation (CV) is the sample standard deviation "
          "over the mean across a tool's successful runs, per site; the table gives its median over sites. Sites "
          "with a mean of 0 have no CV and are counted separately.")
        w("")
        w("| Tool | Audit-site pairs checked | Pairs with differing outcome | Audits with at least one unstable site |")
        w("|---|---|---|---|")
        for t in st["tools"]:
            d = st["per_tool"][t]
            w(f"| {TOOL_LABEL[t]} | {d['audits_checked_pairs']} | {d['audit_outcomes_unstable']} | "
              f"{len(d['unstable_audits'])} |")
        w("")
        for t in st["tools"]:
            d = st["per_tool"][t]
            if d["unstable_audits"]:
                w(f"{TOOL_LABEL[t]}: audits with an unstable site (sites unstable / sites checked):")
                w("")
                for u in d["unstable_audits"]:
                    w(f"- {u['audit']} ({u['category']}): {u['sites_unstable']} / {u['sites_checked']}")
                w("")
        w("| Tool | " + " | ".join(m[1] for m in QUALITY_METRICS) + " |")
        w("|---|" + "---|" * len(QUALITY_METRICS))
        for t in st["tools"]:
            cells = []
            for aid, _label in QUALITY_METRICS:
                c = st["per_tool"][t]["metric_cv"][aid]
                cells.append(f"{_num(c['median_cv'], 4)} ({c['sites_used']} sites"
                             + (f", {c['sites_excluded_mean_zero']} mean 0" if c["sites_excluded_mean_zero"] else "")
                             + ")")
            w(f"| {TOOL_LABEL[t]} | " + " | ".join(cells) + " |")
        w("")


def render_report(results: dict) -> str:
    an = analyze(results)
    meta = results.get("meta", {})
    tools = an["tools"]
    L: list[str] = []
    w = L.append
    w(f"# Lighthouse benchmark report ({str(meta.get('date_utc', ''))[:10]})")
    w("")
    w("Generated by `run_bench.py` from `results.json`. Nothing in this file is edited by hand.")
    w("")
    w("## Environment and versions")
    w("")
    lh = meta.get("lighthouse") or {}
    wf = meta.get("webfold") or {}
    w(f"- Tools run: {', '.join(TOOL_LABEL[t] for t in tools) or 'none'}")
    w(f"- Google Lighthouse: {lh.get('version', 'not run')}; Chromium: `{lh.get('chrome_path', 'n/a')}` "
      f"({lh.get('chrome_version', 'n/a')}); flags: `{lh.get('chrome_flags', 'n/a')}`"
      + (f"; flags used for the final run after fallback: `{lh.get('chrome_flags_used', '')}`"
         if lh.get("chrome_flags_used") and lh.get("chrome_flags_used") != lh.get("chrome_flags") else ""))
    if wf:
        bin_ = wf.get("binary", {})
        w(f"- webfold: `{bin_.get('path', 'n/a')}`, profile {bin_.get('profile', 'n/a')}, "
          f"sha256 {str(bin_.get('sha256', 'n/a'))[:16]}..., mtime {bin_.get('mtime_utc', 'n/a')}; "
          f"reported as `{wf.get('version', 'n/a')}`")
        end_bin = wf.get("binary_end")
        if end_bin:
            same = end_bin.get("sha256") == bin_.get("sha256")
            w(f"- webfold binary at the end of the run: sha256 {str(end_bin.get('sha256', 'n/a'))[:16]}..., "
              + ("the same file as at the start." if same else "CHANGED during the run: timings mix two builds."))
    w(f"- Form factor: {meta.get('form_factor', 'n/a')}; runs per site and tool: {meta.get('runs', 'n/a')}; "
      f"sites: {len(sites_present(results))}; transport: plain HTTP on 127.0.0.1")
    la = meta.get("load_average", {})
    w(f"- Load average (1, 5, 15 min) at start: {la.get('start', 'n/a')}; at end: {la.get('end', 'n/a')}; "
      f"CPUs: {meta.get('machine', {}).get('cpu_count', 'n/a')}; memory GB: "
      f"{meta.get('machine', {}).get('memory_gb', 'n/a')}")
    w("")

    w("## 1. Success rate")
    w("")
    w("| Tool | Runs | Succeeded | Success rate |")
    w("|---|---|---|---|")
    for t in tools:
        s = an["success"][t]
        w(f"| {TOOL_LABEL[t]} | {s['runs']} | {s['ok']} | {_pct(s['rate'])} |")
    for t in tools:
        for f in an["success"][t]["failures"]:
            w(f"- Failed run, {TOOL_LABEL[t]}, {f['site']} run {f['run']}"
              f"{' (timed out)' if f['timed_out'] else ''}: `{f['error']}`")
    w("")

    det = an["detection"]
    w("## 2. Planted-condition detection")
    w("")
    w("A planted condition is detected when the expected audit is decided and fails (score below 0.9) in "
      "the site verdict. `not scored` means the audit was notApplicable, manual, error or absent for that tool. "
      f"Planted sites with an expected audit: {len(det['planted_sites'])}. "
      "Sites with no expected audit, excluded from recall (the negative sites plant nothing a tool should flag; "
      "seo-small-font has no Lighthouse 13.6.0 audit): "
      f"{', '.join(det['unscored_sites']) or 'none'}.")
    w("")
    w("| Tool | Detected | Recall |")
    w("|---|---|---|")
    for t in tools:
        p = det["per_tool"][t]
        w(f"| {TOOL_LABEL[t]} | {p['detected']} / {p['planted']} | {_pct(p['recall'])} |")
    w("")
    w("Recall by category:")
    w("")
    w("| Category | " + " | ".join(TOOL_LABEL[t] for t in tools) + " |")
    w("|---|" + "---|" * len(tools))
    cats = sorted({c for t in tools for c in det["per_tool"][t]["by_category"]})
    for c in cats:
        cells = []
        for t in tools:
            bc = det["per_tool"][t]["by_category"].get(c)
            cells.append("n/a" if not bc else f"{bc['detected']} / {bc['planted']} ({_pct(bc['recall'])})")
        w(f"| {c} | " + " | ".join(cells) + " |")
    w("")
    w("Per fixture:")
    w("")
    w("| Fixture | Category | Expected audit | " + " | ".join(
        f"{TOOL_LABEL[t]} status (score)" for t in tools) + " |")
    w("|---|---|---|" + "---|" * len(tools))
    if tools:
        for row in det["per_tool"][tools[0]]["rows"]:
            cells = []
            for t in tools:
                r = next(x for x in det["per_tool"][t]["rows"] if x["site"] == row["site"])
                cells.append(f"{r['status']} ({_num(r['score'])}, {r['fail_runs']}/{r['runs']} runs fail)")
            w(f"| {row['site']} | {row['category']} | {row['expected_audit']} | " + " | ".join(cells) + " |")
    w("")
    w("Supplementary, not the protocol: counting an expected audit as failing whenever its median score is below "
      "0.9, whatever its display mode (informative audits included):")
    w("")
    for t in tools:
        p = det["per_tool"][t]
        w(f"- {TOOL_LABEL[t]}: {p['detected_any_mode']} / {p['planted']} ({_pct(p['recall_any_mode'])})")
    w("")
    w("Control page (no condition planted): audits that fail, with the number of runs in which they failed.")
    w("")
    for t in tools:
        fa = det["per_tool"][t]["control_false_alarms"]
        w(f"- {TOOL_LABEL[t]}: {len(fa)} failing audits on the control" + (
            ": " + ", ".join(f"{x['audit']} ({x['fail_runs']}/{x['runs']})" for x in fa) if fa else "."))
    w("")

    ag = an["agreement"]
    w("## 3. Audit agreement")
    w("")
    if not ag.get("available"):
        w("Not available: both tools are needed.")
    else:
        w(f"Pairs (site, audit) that both tools decided: {ag['pairs']}. Both pass or both fail: "
          f"{ag['agree']} ({_pct(ag['share'])}).")
        w("")
        w("| Category | Pairs | Agree | Share |")
        w("|---|---|---|---|")
        for c, v in ag["by_category"].items():
            w(f"| {c} | {v['pairs']} | {v['agree']} | {_pct(v['share'])} |")
        w("")
        w("Audits that disagree most often (sites where one tool fails the audit and the other passes it):")
        w("")
        if ag["top_disagreements"]:
            w("| Audit | Category | Disagreements | Direction |")
            w("|---|---|---|---|")
            for d in ag["top_disagreements"]:
                dirn = "; ".join(f"{k}: {v}" for k, v in d["direction"].items())
                w(f"| {d['audit']} | {d['category']} | {d['disagreements']} | {dirn} |")
        else:
            w("None.")
        w("")
        w("Audits one tool did not decide (error, notApplicable, manual, informative or absent) where the other "
          "tool did decide, counted per (site, audit):")
        w("")
        for t in tools:
            u = ag["unscored"][t]
            w(f"- {TOOL_LABEL[t]}: {u['unscored_where_other_scored']} pairs. Most common: "
              + (", ".join(f"{k} x{n}" for k, n in u["top"][:10]) or "none") + ".")
        w("")
        w("webfold error messages (its known gaps). x is the number of (run, audit) occurrences in its successful runs:")
        w("")
        if ag["webfold_error_messages"]:
            for e in ag["webfold_error_messages"]:
                w(f"- x{e['count']}: `{e['message'][:240]}` (audits: {', '.join(e['audits'])})")
        else:
            w("None.")
        w("")

    cs = an["categories"]
    w("## 4. Category scores")
    w("")
    if not cs.get("available"):
        w("Not available: both tools are needed.")
    else:
        w("Category score x 100, median over each tool's successful runs. Mean absolute difference, Pearson and "
          "Spearman are across sites that both tools scored.")
        w("")
        w("| Category | Sites compared | webfold missing | Mean abs diff | Mean webfold | Mean Lighthouse | Pearson | Spearman |")
        w("|---|---|---|---|---|---|---|---|")
        for c in cs["categories"]:
            v = cs["per_category"][c]
            w(f"| {c} | {v['sites_compared']} | {v['webfold_missing']} | {_num(v['mean_abs_diff'])} | "
              f"{_num(v['mean_webfold'])} | {_num(v['mean_lighthouse'])} | {_num(v['pearson'])} | "
              f"{_num(v['spearman'])} |")
        w("")
        w("Per fixture and category (webfold / Lighthouse, x 100; `-` = not scored by webfold):")
        w("")
        w("| Site | " + " | ".join(cs["categories"]) + " |")
        w("|---|" + "---|" * len(cs["categories"]))
        sites = sorted({r["site"] for r in cs["rows"]})
        for s in sites:
            cells = []
            for c in cs["categories"]:
                r = next(x for x in cs["rows"] if x["site"] == s and x["category"] == c)
                cells.append(f"{_num(r['webfold'], 1) if r['webfold'] is not None else '-'} / "
                             f"{_num(r['lighthouse'], 1) if r['lighthouse'] is not None else '-'}")
            w(f"| {s} | " + " | ".join(cells) + " |")
        w("")

    ms = an["metrics"]
    w("## 5. Metrics")
    w("")
    w("**Read this first.** webfold's metric values are modelled on its own engine (its audits set "
      "`modelled: true`). Lighthouse's values are simulated from a Chrome trace (Lighthouse's throttling "
      "model applied to a trace of the real page load). The two are not measurements of the same thing, "
      "so the differences below mix engine and model differences.")
    w("")
    if not ms.get("available"):
        w("Not available: both tools are needed.")
    else:
        w("| Metric | Sites | Median abs diff | Median rel diff | Rel pairs (lh > 0) | Spearman | webfold modelled |")
        w("|---|---|---|---|---|---|---|")
        for aid, label in METRICS:
            m = ms["metrics"][aid]
            unit = m["unit"]
            w(f"| {label} ({aid}, {unit}) | {m['sites_compared']} | {_num(m['median_abs_diff'], 3)} | "
              f"{_pct(m['median_rel_diff'])} | {m['rel_pairs']} | {_num(m['spearman'], 3)} | "
              f"{m['webfold_modelled_runs']} / {m['webfold_audit_runs']} runs |")
        w("")
        dg = ms["diagnostics"]
        for t in tools:
            d = dg[t]
            w(f"- {TOOL_LABEL[t]}: Speed Index equals FCP in {d['speed_index_equals_fcp_runs']} of "
              f"{d['runs_with_both']} runs that have both values. Distinct per-site medians across the 30 sites "
              f"(of at most 30): " + ", ".join(f"{label} {d['distinct_site_medians'][aid]}"
                                             for aid, label in METRICS) + ".")
        w("")
        w("Per-site values are the median over each tool's successful runs. Relative difference is "
          "|webfold - Lighthouse| / Lighthouse, taken only where Lighthouse's value is above 0. Spearman is "
          "across sites.")
        w("")

    sp = an["speed"]
    w("## 6. Speed and resources")
    w("")
    profile = (meta.get("webfold") or {}).get("binary", {}).get("profile", "unknown")
    w("Lighthouse's wall time includes starting Chromium and loading the page in a throttled simulation; "
      "webfold's includes only its own process. webfold ran the "
      f"{profile} build recorded above; its timings apply to that build profile only.")
    w("")
    w("| Tool | Runs | Median wall s | Min / max wall s | Median CPU s (wait4) | Median peak RSS MB (wait4, largest process) | "
      "Median tree peak RSS MB (sampled sum) | Median tree CPU s (sampled) | Median tree processes | Pages per minute |")
    w("|---|---|---|---|---|---|---|---|---|---|")
    for t in tools:
        s = sp[t]
        w(f"| {TOOL_LABEL[t]} | {s['runs_ok']} | {_num(s['median_wall_s'], 3)} | "
          f"{_num(s['min_wall_s'], 3)} / {_num(s['max_wall_s'], 3)} | {_num(s['median_cpu_s'], 3)} | "
          f"{_num(s['median_peak_rss_mb_wait4'], 1)} | {_num(s['median_tree_peak_rss_mb'], 1)} | "
          f"{_num(s['median_tree_cpu_s'], 3)} | {_num(s['median_tree_max_procs'], 1)} | "
          f"{_num(s['pages_per_minute'], 2)} |")
    w("")
    w("What the columns cover: wait4 CPU and peak RSS are for the direct child and the processes it reaped; "
      "wait4's peak RSS is the largest single process, not a sum. The tree columns sample /proc every 100 ms "
      "over the child and its descendants: tree peak RSS is the largest sum of resident memory seen in one "
      "sample (shared pages are counted once per process), and tree CPU is the root's own CPU plus its reaped "
      "children at its last sample. Pages per minute is 60 divided by the median wall time of one page.")
    w("")

    _render_wide(L, w, an, results)

    w("## 12. Limits")
    w("")
    for line in LIMITS:
        w(f"- {line}".replace("{WEBFOLD_PROFILE}", profile))
    w("")
    return "\n".join(L)


LIMITS = [
    "Fixtures are synthetic. The basic sites (group basic) have one planted condition each on a minimal template. "
    "The heavy sites and the optimised site are larger, and several audits can fail on one of them. Only the "
    "primary expected audit enters recall; the others are listed in section 10. Real sites combine conditions "
    "at a larger scale, so interactions between audits are not tested.",
    "The second origin is another loopback port on 127.0.0.1: a different origin on the same host. It has no CDN, "
    "DNS, TLS or connection-setup cost, and a tool may classify it as third-party by origin alone.",
    "Slow responses are fixed holds in the fixture server (`_delays.json`). They show how each tool reacts to a slow "
    "document, stylesheet or redirect; they are not measurements of real network latency.",
    "The uncompressed-text site turns gzip off on purpose (`_options.json`). The other sites are gzipped for clients "
    "that send Accept-Encoding gzip, as the sibling server does.",
    "The heavy sites' ground truth was written from the planted condition. Before the run, a one-run pilot of each "
    "site was used only to fix broken fixtures (missing resources, delays that did not apply). The expected audit "
    "is the audit the condition should trigger, not what either tool reports. An expected audit that Lighthouse "
    "passes is a recorded miss.",
    "Font files are copies of system TrueType fonts (Carlito and Caladea, both under the SIL Open Font License). No "
    "font was generated or subset, so the files are large and their glyphs are not the target's.",
    "Decided coverage is measured over Lighthouse's universe on these pages: the (site, audit) pairs Lighthouse "
    "scored or marked not-applicable. Audits Lighthouse does not run here are not counted, so this is not coverage "
    "of Lighthouse's whole audit list.",
    "TTI is the `interactive` audit in both tools. webfold's values for it are as its engine reports them.",
    "Stability uses three runs per tool. An outcome that flips once in three runs, or a CV from three values, is weak "
    "evidence of instability.",
    "Each condition maps to one expected audit by a hand-written table (`ground_truth.json`). Recall says nothing "
    "about other audits that should fail. Audits that fail as side effects are reported only for the control.",
    "The planted-condition table was checked against Lighthouse 13.6.0 output for presence and category, not "
    "against webfold's output. Conditions that a tool does not see in headless Chromium (for example "
    "geolocation and deprecated-API use) are recorded as misses, not swapped for other audits.",
    "seo-small-font has no Lighthouse 13.6.0 audit and is not scored by either tool here.",
    "Runs are plain HTTP on 127.0.0.1. Lighthouse treats localhost as a secure origin, so is-on-https passes for "
    "both tools. No certificate handling is exercised. No real network, CDN, TLS or DNS latency is present.",
    "Lighthouse runs a simulated throttled network and CPU (mobile preset by default). webfold's metrics come from "
    "its own engine and are modelled. Metric agreement is therefore agreement between two models, not "
    "validation against real user timing.",
    "Each run starts Lighthouse's Chromium afresh, so its wall time includes browser start-up. A warm browser "
    "would be faster; webfold has no browser at all.",
    "webfold ran the {WEBFOLD_PROFILE} build recorded in the environment section. Its speed and memory are for "
    "that build profile only; a different profile would give different figures, and webfold is not "
    "Lighthouse's runtime.",
    "Speed and memory come from a small number of runs on a shared machine. Other builds were running, so the "
    "load average is recorded for the start and end of the run. Treat medians as indicative.",
    "Peak RSS from wait4 is the largest single process, and the sampled tree sum double-counts shared pages. "
    "Neither is an exact memory footprint.",
    "Verdicts use the median score over successful runs. With three runs, one outlier run does not change a "
    "verdict; with fewer successful runs it can.",
    "Category and metric correlations use one value per site, over a small number of sites, and are unreliable "
    "as estimates of agreement in general.",
    "Audit agreement counts pairs of (site, audit) where both tools decided. Audits that only one tool runs, and "
    "audits that are notApplicable on every fixture, do not contribute.",
    "The control page is a single page. False alarms on it do not show how often the tools misfire on real pages.",
]
