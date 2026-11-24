#!/usr/bin/env python3
"""Bucket every truth row that a webfold mode did NOT cover into one root-cause class, using the other tools' per-URL
scores (score.py output) as controls. First matching rule wins:

  robots_gate        the runner's robots.txt gate refused the URL (webfold modes only; the baselines do not check robots)
  sandbox_egress     the sandbox's egress proxy, not the site, refused the request
  document           the URL is a PDF/Office file (curl content-type, or a .pdf/.doc(x)/.xls(x)/.ppt(x) URL)
  site_refused_all   curl AND playwright also got no page (blocked / http_error / network_error / timeout)
  fetch_path         another webfold mode (--ref-webfold, default webfold-native) covers it: acquisition difference
  extractor          curl covers it, `webfold-md` on curl's own HTML does not: pure extraction loss
  js_required        playwright (page scripts run) covers it, curl does not
  low_both           fetched, but curl and playwright also fall below 10% (page text is not in the served HTML / snippet drift)
  other
Usage: analyze_gaps.py SCORE_DIR TOOL [--ref-webfold webfold-native] [--md-dir DIR]
"""
import argparse, collections, json, re
from pathlib import Path

ap = argparse.ArgumentParser()
ap.add_argument("score_dir"); ap.add_argument("tool")
ap.add_argument("--ref-webfold", default="webfold-native")
ap.add_argument("--md-dir", help="score dir holding per_url_webfold-md.jsonl (default: score_dir)")
a = ap.parse_args()
L = lambda d, t: {r["id"]: r for r in map(json.loads, open(Path(d) / f"per_url_{t}.jsonl"))} if (Path(d) / f"per_url_{t}.jsonl").exists() else {}
w, cu, pw = L(a.score_dir, a.tool), L(a.score_dir, "curl"), L(a.score_dir, "playwright")
rf, md = L(a.score_dir, a.ref_webfold), L(a.md_dir or a.score_dir, "webfold-md")
NOPAGE = {"blocked", "http_error", "network_error", "timeout", "sandbox_egress", "empty"}
cnt, ids = collections.Counter(), collections.defaultdict(list)
for i, r in w.items():
    if not r["has_truth"] or r["covered"]:
        continue
    c, p = cu.get(i, {}), pw.get(i, {})
    doc = bool(re.search(r"\.(pdf|docx?|xlsx?|pptx?)(\?|#|$)", r["url"], re.I)) or "pdf" in str(c.get("error", "")).lower()
    if r["cause"] == "robots":
        k = "robots_gate"
    elif r["cause"] == "sandbox_egress":
        k = "sandbox_egress"
    elif doc:
        k = "document"
    elif c.get("cause") in NOPAGE and p.get("cause") in NOPAGE:
        k = "site_refused_all"
    elif rf.get(i, {}).get("covered") and a.tool != a.ref_webfold:
        k = "fetch_path"
    elif c.get("covered") and md and not md.get(i, {}).get("covered", True):
        k = "extractor"
    elif c.get("cause") in ("low_coverage", "success") and not c.get("covered") and not p.get("covered"):
        k = "low_both"
    elif p.get("covered") and not c.get("covered"):
        k = "js_required"
    else:
        k = "other"
    cnt[k] += 1; ids[k].append(i)
n = sum(1 for r in w.values() if r["has_truth"])
print(f"{a.tool}: {n} truth rows, {sum(1 for r in w.values() if r['has_truth'] and r['covered'])} covered, {sum(cnt.values())} not covered")
for k, v in cnt.most_common():
    print(f"  {k:18s} {v:4d}  e.g. {ids[k][:8]}")
