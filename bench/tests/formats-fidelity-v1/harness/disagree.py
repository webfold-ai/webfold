#!/usr/bin/env python3
"""List every file where webfold and another tool differ materially, with who is wrong.

  disagree.py FORMAT[,FORMAT...] [--label after] [--delta 0.10]

A file is listed for a tool when both converted it and their `overall` scores differ by at least DELTA, or when
one converted it and the other failed. Verdict:
  generated truth   decided by the truth file (the lower score is wrong);
  golden/reference  scores are agreement, not truth, so the verdict comes from harness/annotations.json
                    (a hand review of the two outputs against the source document) and is
                    `unreviewed` until someone has looked.
Output: results/disagreements.<format>.md (all rows) and results/disagreements.<format>.tsv.
"""
import json, pathlib, sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
a = sys.argv
LABEL = a[a.index("--label") + 1] if "--label" in a else "after"
DELTA = float(a[a.index("--delta") + 1]) if "--delta" in a else 0.10
ANN = json.loads((ROOT / "harness" / "annotations.json").read_text()) if (ROOT / "harness" / "annotations.json").exists() else {}
KEYS = ["token_f1", "headings", "items", "cells", "links", "notes", "speaker_notes", "comments", "formula_values", "images", "spine_order"]

for fmt in a[1].split(","):
    p = ROOT / "results" / f"{fmt}.files.{LABEL}.json"
    if not p.exists():
        continue
    rows = []
    for r in json.loads(p.read_text())["files"]:
        w = r["tools"].get("webfold")
        if not w:
            continue
        for t, x in r["tools"].items():
            if t == "webfold" or x["status"] == "unsupported":
                continue
            if w["status"] == "ok" and x["status"] == "ok":
                wo, xo = w.get("overall"), x.get("overall")
                if wo is None or xo is None or abs(wo - xo) < DELTA:
                    continue
                gap = max(KEYS, key=lambda k: abs((w.get(k) if w.get(k) is not None else 0) - (x.get(k) if x.get(k) is not None else 0)) if (w.get(k) is not None or x.get(k) is not None) else -1)
                kind = r["expected_kind"]
                verdict = ("ours wrong" if wo < xo else "theirs wrong") if kind == "gen" else ANN.get(r["id"], {}).get("verdict", "unreviewed")
                why = ANN.get(r["id"], {}).get("why", "")
                rows.append((r["id"], r["source"], kind, round(wo, 3), t, round(xo, 3), gap, verdict, why))
            elif w["status"] != "ok" and x["status"] == "ok":
                rows.append((r["id"], r["source"], r["expected_kind"], w["status"], t, round(x.get("overall") or 0, 3), "webfold failed", "ours wrong", ANN.get(r["id"], {}).get("why", "")))
            elif w["status"] == "ok" and x["status"] != "ok":
                rows.append((r["id"], r["source"], r["expected_kind"], round(w.get("overall") or 0, 3), t, x["status"].split(":")[0], "other tool failed", "theirs wrong", ""))
    rows.sort(key=lambda z: (z[7], z[0], z[4]))
    out = ["# %s: files where webfold and another tool differ (label %s, delta >= %.2f)\n" % (fmt, LABEL, DELTA),
           "| file | suite | expected | webfold | tool | tool score | driver | verdict | why |", "|---|---|---|---|---|---|---|---|---|"]
    out += ["| " + " | ".join(str(c).replace("|", "/")[:90] for c in r) + " |" for r in rows]
    (ROOT / "results" / f"disagreements.{fmt}.md").write_text("\n".join(out) + "\n")
    (ROOT / "results" / f"disagreements.{fmt}.tsv").write_text("\n".join("\t".join(str(c) for c in r) for r in rows) + "\n")
    # same line layout as bench/benches/latex-vs-pandoc/disagreements.txt: file, metric, ours=, other=
    (ROOT / "results" / f"disagreements.{fmt}.txt").write_text("".join("%s\t%s\tours=%s\t%s=%s\t[%s]\n" % (r[0], r[6], r[3], r[4], r[5], r[7]) for r in rows))
    print(fmt, len(rows), "rows;", {v: sum(1 for r in rows if r[7] == v) for v in sorted({r[7] for r in rows})})
