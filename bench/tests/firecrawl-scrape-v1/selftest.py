#!/usr/bin/env python3
"""Sanity checks of the reimplemented scorer (no network).

  python3 selftest.py [--dataset CSV] [--results-dir DIR --tool playwright]

 (a) truth_text scored against itself            -> must be 100% covered
 (b) empty output                                -> must be 0% covered
 (c) lie_text as the output                      -> coverage should be ~0 (it is non-core text)
 (d) mismatched pairs: row i truth vs the OUTPUT OF A DIFFERENT URL (from a results
     file): false-positive rate of the 10% rule; also at 5%/20%/30%
 (e) coverage of the real page for one tool at thresholds 5/10/20/30% (sensitivity)
"""
import argparse
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import DEFAULT_DATASET, load_dataset, read_jsonl, score_row  # noqa: E402

ap = argparse.ArgumentParser()
ap.add_argument("--dataset", default=str(DEFAULT_DATASET))
ap.add_argument("--results-dir")
ap.add_argument("--tool", default="playwright")
ap.add_argument("--out")
ap.add_argument("--recall-key", default="recall", help="recall (bigram, primary) | recall_uni | recall_5gram")
a = ap.parse_args()
rows = [r for r in load_dataset(a.dataset) if r["truth"].strip()]
res = {"n_truth_rows": len(rows)}
res["a_self_covered"] = sum(bool(score_row(r, r["truth"])["covered"]) for r in rows) / len(rows)
res["b_empty_covered"] = sum(bool(score_row(r, "")["covered"]) for r in rows) / len(rows)
lr = [r for r in rows if r["lie"].strip()]
res["c_lie_as_output_covered"] = sum(bool(score_row(r, r["lie"])["covered"]) for r in lr) / len(lr)
if a.results_dir:
    recs = {r["id"]: r for r in read_jsonl(Path(a.results_dir) / f"{a.tool}.jsonl") if r["outcome"] == "ok"}
    byid = {r["id"]: r for r in rows}
    ids = [i for i in byid if i in recs]
    other = ids[1:] + ids[:1]
    rec_ = {t: [] for t in (0.05, 0.10, 0.20, 0.30)}
    real = {t: [] for t in rec_}
    for i, j in zip(ids, other):
        rr = score_row(byid[i], recs[j]["text"])[a.recall_key]
        rl = score_row(byid[i], recs[i]["text"])[a.recall_key]
        for t in rec_:
            rec_[t].append(rr >= t)
            real[t].append(rl >= t)
    res["tool"] = a.tool
    res["recall_key"] = a.recall_key
    res["n_pairs"] = len(ids)
    res["d_mismatched_pair_false_positive_rate_by_threshold"] = {str(t): sum(v) / len(v) for t, v in rec_.items()}
    res["e_coverage_of_fetched_pages_by_threshold"] = {str(t): sum(v) / len(v) for t, v in real.items()}
print(json.dumps(res, indent=1))
if a.out:
    Path(a.out).write_text(json.dumps(res, indent=1))
