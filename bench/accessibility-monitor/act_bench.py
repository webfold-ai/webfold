#!/usr/bin/env python3
"""Run native Webfold against a pinned W3C ACT manifest; never count an unknown as a pass."""
import argparse
import hashlib
import json
import pathlib
import re
import subprocess
import time
from collections import Counter
from urllib.parse import urlsplit

# Candidate rule equivalences, not W3C-certified mappings. A mismatch is an observed
# distinction to investigate, not silently dismissed. Complex multi-rule equivalences await review.
MAP = {
    "97a4e1": ["button-name"],
    "23a2a8": ["image-alt", "role-img-alt"],
    "c487ae": ["link-name", "area-alt"],
    "59796f": ["input-image-alt"],
    "b5c3f8": ["html-has-lang"],
    "bf051a": ["html-lang-valid"],
    "2779a5": ["document-title"],
    "674b10": ["aria-roles"],
}
MANIFEST_URL = "https://www.w3.org/WAI/content-assets/wcag-act-rules/testcases.json"
BASE = "https://www.w3.org/WAI/content-assets/wcag-act-rules/testcases/"
MAX_REPORT = 32 * 1024 * 1024

def manifest(path, sha):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != sha:
        raise ValueError("manifest digest mismatch")
    doc = json.loads(data)
    rows = doc["testcases"]
    if doc["count"] != len(rows) or len(rows) > 10000:
        raise ValueError("manifest count invalid")
    keys = set()
    for row in rows:
        rid, tid, url = row["ruleId"], row["testcaseId"], row["url"]
        if not re.fullmatch(r"[a-z0-9]{6}", rid) or not re.fullmatch(r"[a-f0-9]{40,64}", tid):
            raise ValueError("invalid case identity")
        if (rid, tid) in keys or row["expected"] not in {"passed", "failed", "inapplicable"}:
            raise ValueError("duplicate or invalid case")
        if not url.startswith(BASE) or urlsplit(url).netloc != "www.w3.org" or not url.startswith(BASE + rid + "/"):
            raise ValueError("unexpected fixture destination")
        keys.add((rid, tid))
    return rows

def verdict(report, ids):
    if not isinstance(report, dict) or report.get("runtimeError"):
        return "error"
    a = report.get("webfoldAccessibility")
    if not isinstance(a, dict) or a.get("schema") != "webfold-accessibility-v1" or a.get("state") != "complete":
        return "not_measured"
    rows = a.get("rules", [])
    if len(rows) != 105 or a.get("expectedRules") != 105 or len({x["id"] for x in rows}) != 105:
        return "not_measured"
    states = {r["id"]: r["state"] for r in rows}
    observed = [states.get(i, "not_measured") for i in ids]
    if any(x not in {"passed", "failed", "inapplicable", "incomplete"} for x in observed):
        return "not_measured"
    if "failed" in observed:
        return "failed"
    if "incomplete" in observed:
        return "incomplete"
    if "passed" in observed:
        return "passed"
    return "inapplicable"

def select(rows, limit):
    # Deterministic stratified round robin across rule and expected verdict.
    groups = {}
    for r in rows:
        if r["ruleId"] in MAP and r.get("approved") is True:
            groups.setdefault((r["ruleId"],r["expected"]), []).append(r)
    for v in groups.values():
        v.sort(key=lambda r: r["testcaseId"])
    out = []
    while len(out) < limit and any(groups.values()):
        for key in sorted(groups):
            if groups[key] and len(out) < limit:
                out.append(groups[key].pop(0))
    return out

def evaluate(rows, run, limit):
    selected = select(rows, limit)
    results = []
    for row in selected:
        begin = time.monotonic()
        try:
            report, reason = run(row["url"])
            actual = verdict(report, MAP[row["ruleId"]]) if report is not None else reason
        except (ValueError, KeyError, TypeError, OSError):
            actual = "error"
        results.append({"rule_id": row["ruleId"], "case_id": row["testcaseId"],
                        "url": row["url"], "expected": row["expected"], "actual": actual,
                        "elapsed_ms": round((time.monotonic()-begin)*1000, 2)})
    counts = Counter(r["actual"] for r in results)
    matches = sum(r["actual"] == r["expected"] for r in results)
    decisions = sum(counts[x] for x in ("passed","failed","inapplicable"))
    return {"source": MANIFEST_URL, "manifest_cases": len(rows),
            "manifest_rules": len({r["ruleId"] for r in rows}),
            "approved_cases": sum(r.get("approved") is True for r in rows),
            "mapped_approved_cases": sum(r.get("approved") is True and r["ruleId"] in MAP for r in rows),
            "candidate_mapping": MAP, "selected": len(selected), "decided": decisions,
            "matched": matches, "disagreed": decisions-matches, "outcomes": dict(counts),
            "agreement_among_decided": matches/decisions if decisions else None,
            "agreement_all_selected": matches/len(selected) if selected else None,
            "results": results}

def native(binary, url):
    try:
        p = subprocess.run([binary,"lighthouse",url,"--only-categories","accessibility","--output","json","--quiet"],capture_output=True,timeout=90,check=False)
    except subprocess.TimeoutExpired:
        return None,"timeout"
    except FileNotFoundError:
        return None,"not_measured"
    if p.returncode or len(p.stdout)>MAX_REPORT:
        return None,"error"
    report=json.loads(p.stdout)
    if report.get("requestedUrl")!=url or report.get("finalDisplayedUrl")!=url:
        return None,"error"
    return report,None

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--manifest", type=pathlib.Path, required=True)
    p.add_argument("--sha256",required=True)
    p.add_argument("--binary",default="webfold")
    p.add_argument("--limit",type=int,default=24)
    p.add_argument("--inventory-only",action="store_true")
    p.add_argument("--output",type=pathlib.Path,required=True)
    args=p.parse_args()
    if not 1 <= args.limit <= 500:
        p.error("bounded --limit required")
    rows=manifest(args.manifest,args.sha256)
    result=evaluate(rows, (lambda _: (None,"not_measured")) if args.inventory_only else lambda url: native(args.binary,url),args.limit)
    result["manifest_sha256"]=args.sha256
    result["mode"]="inventory_only" if args.inventory_only else "native"
    with args.output.open("x") as f:
        json.dump(result,f,indent=2);f.write("\n")
    print(json.dumps({k:v for k,v in result.items() if k!="results"},indent=2))

if __name__ == "__main__": main()
