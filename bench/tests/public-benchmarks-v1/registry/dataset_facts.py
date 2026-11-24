"""Facts about firecrawl/scrape-content-dataset-v1 measured from the CSV at the pinned HF revision (no webfold involved).
Usage: python -I dataset_facts.py results/<date>   (downloads 1-0-0.csv, 1.8 MB, into data/, gitignored)"""
import csv, hashlib, json, statistics as st, sys, urllib.request
from pathlib import Path
REV = "aad2b002cd74147236ee6fb4fd7e2bcf28955c3c"
HERE = Path(__file__).resolve().parent
dest = HERE / "data" / "1-0-0.csv"; dest.parent.mkdir(exist_ok=True)
if not dest.exists():
    dest.write_bytes(urllib.request.urlopen(f"https://huggingface.co/datasets/firecrawl/scrape-content-dataset-v1/resolve/{REV}/1-0-0.csv", timeout=60).read())
rows = list(csv.DictReader(dest.open(newline="", encoding="utf-8")))
w = lambda s: len((s or "").split())
t = [w(r["truth_text"]) for r in rows if r["truth_text"].strip()]
l = [w(r["lie_text"]) for r in rows if r["lie_text"].strip()]
out = {"revision": REV, "sha256": hashlib.sha256(dest.read_bytes()).hexdigest(), "rows": len(rows), "columns": list(rows[0].keys()),
       "rows_with_error": sum(1 for r in rows if (r["error"] or "").strip()), "empty_truth": sum(1 for r in rows if not r["truth_text"].strip()),
       "truth_words": {"n": len(t), "mean": round(st.mean(t), 1), "mean_over_all_1000_rows": round(sum(t) / len(rows), 1), "median": st.median(t), "max": max(t)},
       "lie_words": {"n": len(l), "mean": round(st.mean(l), 1), "mean_over_all_1000_rows": round(sum(l) / len(rows), 1), "median": st.median(l), "max": max(l)},
       "card_says": "~100-word truth snippet, ~10-word lie snippet", "unique_hosts": len({r["url"].split("/")[2] for r in rows})}
Path(sys.argv[1]).mkdir(parents=True, exist_ok=True)
Path(sys.argv[1], "dataset_facts.json").write_text(json.dumps(out, indent=1)); print(json.dumps(out, indent=1))
