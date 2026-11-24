#!/usr/bin/env python3
"""CER on the 8 superdocuments fixtures, same definition as bench/ocr-vs-incumbents (2026-10-14):
strip `<!-- page N -->` marker lines, keep only alphanumeric characters lowercased, Levenshtein distance
divided by the reference length; None when either side is empty.

usage: score_fixtures.py --out OUT_DIR --fixtures DIR [--tools a,b]   (OUT_DIR from run_extract.py --fixtures ...)
       median wall time is taken over runs.jsonl rows of the fixture (see run_extract.py --rounds).
"""
import argparse, json, pathlib, re, statistics, collections
from rapidfuzz.distance import Levenshtein

def norm(s):
    lines = [l.strip() for l in s.splitlines() if l.strip() and not l.strip().startswith("<!-- page ")]
    return "".join(c.lower() for c in "\n".join(lines) if c.isalnum())

ap = argparse.ArgumentParser()
ap.add_argument("--out", required=True)
ap.add_argument("--fixtures", required=True)
ap.add_argument("--tools")
ap.add_argument("--variant", default="protocol", choices=["protocol", "no_html_tags"], help="which CER the table prints (both are in fixtures-cer.json)")
a = ap.parse_args()
out, fx = pathlib.Path(a.out), pathlib.Path(a.fixtures)
rows = [json.loads(l) for l in (out / "runs.jsonl").read_text().splitlines()]
maxr = max(r["round"] for r in rows)
walls = collections.defaultdict(list)
status = {}
for r in rows:
    if r["pdf"].startswith("fixtures/"):
        if r["round"] > 0 or maxr == 0:  # round 0 is the warm-up call when more than one round was run
            walls[(r["tool"], r["pdf"])].append(r["wall_s"])
        if r["round"] == 0:
            status[(r["tool"], r["pdf"])] = r["status"]
tools = a.tools.split(",") if a.tools else sorted({t for t, _ in walls})
res = {}
for t in tools:
    for p in sorted(fx.glob("*.pdf")):
        ref = norm((p.with_suffix(".expected.txt")).read_text())
        md = out / t / "fixtures" / f"{p.stem}_pg1_repeat1.md"
        hyp = norm(md.read_text(errors="replace")) if md.exists() else ""
        cer = None if not ref or not hyp else Levenshtein.distance(ref, hyp) / len(ref)
        # variant: HTML tags (<table><tr><td>...) removed first, so table markup is not charged as text errors
        hyp2 = norm(re.sub(r"<[^>]+>", " ", md.read_text(errors="replace"))) if md.exists() else ""
        cer2 = None if not ref or not hyp2 else Levenshtein.distance(ref, hyp2) / len(ref)
        w = walls[(t, "fixtures/" + p.name)]
        res.setdefault(t, {})[p.stem] = {"cer": None if cer is None else round(cer, 3), "cer_no_html_tags": None if cer2 is None else round(cer2, 3), "status": status.get((t, "fixtures/" + p.name)),
            "median_ms": round(statistics.median(w) * 1000, 1) if w else None, "n_calls": len(w), "out_chars": len(hyp)}
json.dump(res, open(out / "fixtures-cer.json", "w"), indent=1)
names = sorted(next(iter(res.values())))
print("tool".ljust(18) + "".join(n[:14].ljust(16) for n in names))
if a.variant == "no_html_tags":
    for t in tools:
        for n in res[t]:
            res[t][n]["cer"] = res[t][n]["cer_no_html_tags"]
for t in tools:
    print(t.ljust(18) + "".join((("-" if res[t][n]["cer"] is None else f"{res[t][n]['cer']:.3f}") + f" {res[t][n]['median_ms']:.0f}ms").ljust(16) for n in names))
